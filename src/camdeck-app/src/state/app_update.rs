//! App updates: checking, downloading, installing and skipping releases.

use camdeck_config::model::UpdatesConfig;

use crate::update::{CheckOutcome, Release, UpdateError};

use super::effect::Effect;
use super::msg::Msg;
use super::shell::{BannerKind, Dialog, open, push_banner};
use super::{AppState, unrouted, update};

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

/// Drives the app update flow.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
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
        other => unrouted(other),
    }
}

pub(super) fn busy(s: &UpdateStatus) -> bool {
    matches!(
        s,
        UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Installing
    )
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
            let background = background_download(state, metered);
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

/// Whether an automatic check may download a release in the background (ADR-0039): the
/// setting is on, Eco mode is off, the connection is not metered and this is not a developer
/// build.
fn background_download(state: &AppState, metered: bool) -> bool {
    state.settings.updates.auto_download && !state.settings.eco && !metered && !state.dev_build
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
    state.update = if background_download(state, metered) {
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
pub(super) fn skipped(updates: &UpdatesConfig, release: &crate::update::Release) -> bool {
    updates
        .skipped
        .as_deref()
        .and_then(crate::update::Version::parse)
        .is_some_and(|(v, _)| release.version <= v)
}
