# ADR-0039: Background update download and seamless install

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
6 hours old or more (`CHECK_INTERVAL_SECS`), and not while a check, download or install is
running. While an update is `Ready` the check still runs, one at a time, and keeps the staged
update: a newer release that was not skipped replaces it (downloaded in the background when
allowed, otherwise offered with a banner); the same or an older release, or an error, changes
nothing. A manual check always runs.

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

A failed background download stays an offer, except one refused for its signature (ADR-0057):
that shows a warning with the reason, and the update dialog links the release page instead of
offering the same MSI again. When it finishes, the status is `Ready`: an info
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
is not a plain release (`1.2.3`), or when a `Cargo.toml` sits in the exe's folder or above it
and the `INSTALLFOLDER` Windows Installer registered is not the exe's folder (an install
elsewhere on the machine does not count). Such a build checks and shows the dialog, but never downloads in
the background or installs; the dialog says why and links to the release page instead.

**Install.** Peeper checks the staged MSI again (size, SHA-256, UpgradeCode, product name),
picks the install folder, copies its own exe to `<data>\updates\peeper-update-helper.exe`,
starts the copy detached as `--apply-update` with a plan on the command line (including the
expected SHA-256), and closes normally (the bridges get their usual shutdown). The helper:

1. waits up to 60 s for the old process to exit; an `OpenProcess` or wait error counts as "still
   running", and then it installs nothing;
2. waits up to 30 s for every other process whose image lies inside the install folder (the
   bridges, a bundled MediaMTX) to exit. It never kills anything, and a process outside the
   folder, such as a separate MediaMTX, is never looked at. If one is still running it installs
   nothing ("folder busy");
3. hashes the MSI again right before the install and aborts on a mismatch ("unverified"),
   because the updates folder is writable by the user;
4. runs `%SystemRoot%\System32\msiexec.exe` by its absolute path (from `GetSystemDirectoryW`,
   else `SystemRoot`), never by bare name, because the helper's own folder is user-writable:
   `/i "<msi>" /qn /norestart /l*v "<data>\logs\update-<v>.log" INSTALLFOLDER="<folder>"`;
   the per-user MSI needs no elevation and its MajorUpgrade replaces the old version;
5. writes `install-result.txt` and starts `<folder>\peeper.exe` (unless the old one never
   exited).

The helper has no log subscriber, so every failure goes into the report as an `error=` line.
Exit code 0 means installed; 3010 means installed but Windows must restart to finish, so the
report says `restart` and the app shows a warning asking for a restart instead of "Updated";
any other code is a failure. A failed MSI rolls back, so the same path starts the old version.
At the next start Peeper reads the report once and shows the outcome (with the code and the log
path on failure), then deletes staged files that are not newer than the running version. A new
download clears the updates folder but keeps the helper exe and the report.

**Trust anchor.** The SHA-256 comes from the same GitHub release as the MSI. It proves the file
arrived intact and was not changed on disk; it does not prove who built it. The MSI is not
code-signed yet, so a silent install trusts the GitHub release exactly as much as a manual
download from the release page does: anyone who can publish a release on the repository can
ship an update. The UpgradeCode and product name checks stop a wrong file, not a forged one.

**Install folder.** The folder of the running `peeper.exe` wins, because that is the copy the
user starts; the folder Windows Installer registered is read only to log a mismatch (a moved or
hand-copied install). A hand-copied install is updated in place the same way: the MSI installs
into its folder and registers it from then on.

**MSI.** The MSI now remembers `INSTALLFOLDER`: it writes `HKCU\Software\Peeper\InstallFolder`
and reads it back with an `AppSearch` into `INSTALLFOLDER` when the property is not given, and
sets `ARPINSTALLLOCATION`. A plain `msiexec /i` upgrade without `INSTALLFOLDER` therefore stays
in the custom folder. `scripts/installer-smoke.ps1` checks this with MSIs built from the first
(new ProductCode and PackageCode, ProductVersion bumped): one installed with the helper's exact
command line and absolute `msiexec` path, then one without `INSTALLFOLDER`. CI runs that smoke test on a clean Windows runner for
every pull request and push to main (`ci.yml`, job `installer`), not only on a release tag.

## Future: signature

Authenticity needs a signature that does not travel with the release assets. Two options, both
owner steps (buying a certificate, or creating a key and storing it as a CI secret); this ADR
adds no key and no secret:

- **Authenticode.** Sign the MSI (and `peeper.exe`) in `release.yml` with a code-signing
  certificate held as a CI secret. The helper would call `WinVerifyTrust` and check the signer
  after its own checks and before `msiexec`; a failure reports "unverified". (ADR-0057 chose a
  minisign signature instead; the helper now re-verifies that one over a locked handle.)
- **Embedded ed25519 key.** CI signs the `.sha256` file with a private key kept as a CI secret,
  and the public key is compiled into Peeper, which checks the signature before trusting the
  hash. This needs no certificate but adds key rotation to the release process.

## Consequences

- Updates cost one click and no wait, and Peeper comes back by itself.
- Peeper downloads about one MSI per release in the background; Eco mode, a metered link or the
  switch stop that.
- The helper is the same exe, so there is no second binary to sign or ship.
- An install that started from an older build without these changes still uses the old flow
  once; versions after this one update seamlessly.
- The smoke test cannot run on a machine where Peeper is installed for the same user, because it
  would replace that install.
