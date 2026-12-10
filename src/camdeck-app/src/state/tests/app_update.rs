//! Reducer tests: App updates: checks, background downloads, install and skip.

use super::*;

fn release(version: &str) -> Release {
    let asset = |name: String| crate::update::Asset {
        url: format!("https://github.com/lethucthanhtu/peeper/releases/download/v{version}/{name}"),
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
    assert!(matches!(fx.as_slice(), [Effect::DownloadUpdate(r)] if r.msi.name.contains("9.9.9")));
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
    assert!(!st.banners[0].text.contains("1603"));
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
fn a_dev_build_offers_a_newer_release_over_a_staged_one_instead_of_downloading() {
    let now = 2_000_000_000;
    let mut st = state_with(&DeviceId::lan("a"));
    st.dev_build = true;
    st.update = UpdateStatus::Ready(release("9.9.9"), staged("9.9.9"));
    update(&mut st, Msg::AutoUpdateTick(now));
    let fx = update(
        &mut st,
        checked(false, now, Ok(CheckOutcome::Available(release("10.0.0")))),
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(matches!(&st.update, UpdateStatus::Available(r) if r.version.to_string() == "10.0.0"));
}
