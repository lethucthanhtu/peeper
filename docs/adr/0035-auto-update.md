# ADR-0035: Background update download and seamless install

- Status: accepted
- Date: 2026-12-04

## Context

ADR-0024 added an update check over WinHTTP: once a day Peeper asks GitHub for the latest
release, and **About** offers "Download and install". That button downloads the MSI, checks its
SHA-256 and starts `msiexec` with the normal UI, then Peeper quits. Problems:

- The user waits for the download after pressing the button.
- The MSI UI asks for a folder again. The MSI did not remember a custom `INSTALLFOLDER`, so a
  major upgrade without the property installed into the default folder and left two copies.
- Peeper did not start again after the install, and a failed install left no trace in the app.
- A hand-copied `peeper.exe` (no MSI) could not be told apart from an installed one.

## Decision

**Check.** At start and then every 30 minutes a ticker sends `AutoUpdateTick(now)`. The check
runs when **Settings -> Check for updates automatically** is on and the last successful check is
6 hours old or more (`CHECK_INTERVAL_SECS`), and not while a check, download, install or a
ready update is pending. A manual check always runs.

**Background download.** When an automatic check finds a release, Peeper downloads it in the
background if **Settings -> Download updates in the background** is on (default on), Eco mode
(ADR-0034) is off and the connection is not metered (Windows `ConnectionCost`). Otherwise it
shows the old banner and offers the release. The download:

- goes to `<data>\updates\Peeper-<v>-x64.msi.part`, resumes with an HTTP `Range` request and
  retries transient failures after 15 s, 60 s and 5 min;
- is checked against the release's `.sha256` asset;
- is opened with `MsiOpenDatabase` and must have Peeper's UpgradeCode and the product name
  `Peeper`; any other file is deleted;
- reports progress in bytes for the update dialog.

A failed background download stays an offer. When it finishes, the status is `Ready`: an info
banner, a badge on the **About** rail button and a Windows toast all say "Peeper `<v>` is ready
to install" and open the update dialog.

**Update dialog.** A Hearth-style dialog (mockup `docs/design/redesign/screenshots/a-update.png`)
shows the version, the running version and the installer size, the release notes first, a
notice that the installer is checked with SHA-256, the download progress, **Install and
restart** (primary), **Later** and a **Skip this version** link. Pressing install before the
download ends installs as soon as it ends.

**Skip this version.** Saves the version in `config.toml` (`[updates] skipped`), drops the
download in progress and closes the dialog. Automatic checks then stay quiet for that version
and anything older, and offer (and download) only a newer one. A manual check still shows the
skipped version, so the user can change their mind.

**Developer builds.** A build never upgrades itself when the exe sits under a cargo target
folder (a `target` folder, or one holding `CACHEDIR.TAG` or `.rustc_info.json`), when its version
is not a plain release (`1.2.3`), or when no Peeper MSI is registered and a `Cargo.toml` sits in
the exe's folder or above it. Such a build checks and shows the dialog, but never downloads in
the background or installs; the dialog says why and links to the release page instead.

**Install.** Peeper checks the staged MSI again (size, SHA-256, UpgradeCode, product name),
picks the install folder, copies its own exe to `<data>\updates\peeper-update-helper.exe`,
starts the copy detached as `--apply-update` with a plan on the command line, and closes
normally (the bridges get their usual shutdown). The helper:

1. waits up to 60 s for the old process to exit; if it does not, it installs nothing;
2. runs `msiexec /i <msi> /qn /norestart /l*v <data>\logs\update-<v>.log INSTALLFOLDER=<folder>`;
   the per-user MSI needs no elevation and its MajorUpgrade replaces the old version;
3. writes `install-result.txt` and starts `<folder>\peeper.exe`.

A failed MSI rolls back, so the same path starts the old version. At the next start Peeper
reads the report once and shows "Updated to Peeper `<v>`" or the error with the code and the
log path, then deletes staged files that are not newer than the running version.

**Install folder.** The folder of the running `peeper.exe` wins, because that is the copy the
user starts; the folder Windows Installer registered is read only to log a mismatch (a moved or
hand-copied install). A hand-copied install is updated in place the same way: the MSI installs
into its folder and registers it from then on.

**MSI.** The MSI now remembers `INSTALLFOLDER`: it writes `HKCU\Software\Peeper\InstallFolder`
and reads it back with an `AppSearch` into `INSTALLFOLDER` when the property is not given, and
sets `ARPINSTALLLOCATION`. A plain `msiexec /i` upgrade without `INSTALLFOLDER` therefore stays
in the custom folder. `scripts/installer-smoke.ps1` checks this with a second MSI built from the
first (new ProductCode and PackageCode). CI runs that smoke test on a clean Windows runner for
every pull request and push to main (`ci.yml`, job `installer`), not only on a release tag.

## Consequences

- Updates cost one click and no wait, and Peeper comes back by itself.
- Peeper downloads about one MSI per release in the background; Eco mode, a metered link or the
  switch stop that.
- The helper is the same exe, so there is no second binary to sign or ship.
- An install that started from an older build without these changes still uses the old flow
  once; versions after this one update seamlessly.
- The smoke test cannot run on a machine where Peeper is installed for the same user, because it
  would replace that install.
