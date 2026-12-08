//! Check GitHub for a newer Peeper and install it (ADR-0024).
//!
//! The source is the GitHub Releases of [`REPO`]. A release has the tag `v<version>` and two
//! assets: `Peeper-<version>-x64.msi` and `Peeper-<version>-x64.msi.sha256`, plus the minisign
//! signature `Peeper-<version>-x64.msi.minisig` (ADR-0057). [`check`] reads `releases/latest`;
//! [`download`] fetches the MSI and keeps it only when its size and SHA-256 match the `.sha256`
//! asset and its signature verifies with the pinned key ([`release_key`]). Nothing else is ever
//! downloaded or run: every URL must be HTTPS on a GitHub host, and the asset URLs must be
//! exactly the repo's release-download URLs.
//!
//! All network access goes through [`Http`]. The Windows implementation is [`WinHttpClient`]
//! (WinHTTP, the TLS stack of the OS), so `peeper.exe` carries no TLS library of its own
//! (ADR-0012). Tests use a fake and never touch the network.

pub mod helper;
#[allow(unsafe_code)]
mod helper_win;
pub mod install;
#[allow(unsafe_code)]
mod msi;
pub mod release_key;
mod url;
#[allow(unsafe_code)]
mod winhttp;

use std::cmp::Ordering;
use std::fmt;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use minisign_verify::PublicKey;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub use helper::{InstallReport, InstallResult};
pub use helper_win::{WinHelperOs, metered_connection, spawn_helper};
pub use msi::WinMsi;
pub use url::{allowed_host, parse_https};
pub use winhttp::WinHttpClient;

/// The GitHub repository releases come from.
/// The launch argument of the "ready to install" toast; activating it opens the update dialog.
pub const UPDATE_TOAST_LAUNCH: &str = "peeper:update";

pub const REPO: &str = "lethucthanhtu/peeper";
/// The newest MSI size Peeper will download (the real one is a fraction of this).
pub const MAX_MSI_BYTES: u64 = 400 * 1024 * 1024;
/// The release JSON is a few KB; anything bigger is refused.
const MAX_RELEASE_JSON_BYTES: u64 = 1024 * 1024;
/// The `.sha256` asset is one line.
const MAX_SHA_BYTES: u64 = 1024;
/// Release notes longer than this are cut for display.
const MAX_NOTES_CHARS: usize = 4000;

/// The URL of the latest release.
pub fn latest_url() -> String {
    format!("https://api.github.com/repos/{REPO}/releases/latest")
}

/// A `major.minor.patch` version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    /// The version this build was compiled as.
    pub fn current() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).map_or(
            Version {
                major: 0,
                minor: 0,
                patch: 0,
            },
            |(v, _)| v,
        )
    }

    /// Parses `1.2.3` or `v1.2.3`; the flag is `true` for a pre-release (`1.2.3-rc.1`). Build
    /// metadata (`+x`) is ignored. Anything that is not three numbers is `None`.
    pub fn parse(text: &str) -> Option<(Version, bool)> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let (core, pre) = match text.split_once('-') {
            Some((core, _)) => (core, true),
            None => (text, false),
        };
        let core = core.split_once('+').map_or(core, |(c, _)| c);
        let mut parts = core.split('.');
        let mut next = || {
            let p = parts.next()?;
            let numeric = !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit());
            numeric.then(|| p.parse::<u64>().ok()).flatten()
        };
        let version = Version {
            major: next()?,
            minor: next()?,
            patch: next()?,
        };
        parts.next().is_none().then_some((version, pre))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Why a GET failed before there was an HTTP status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpError {
    /// No network, DNS failure, refused or timed-out connection.
    Offline,
    /// The TLS handshake or certificate check failed.
    Tls,
    /// The body is bigger than allowed.
    TooLarge,
    /// The URL is not HTTPS on an allowed host (also for a redirect).
    BadUrl(String),
    /// The caller's sink failed (for example the disk is full).
    Sink(String),
    /// Anything else, with the Windows error code.
    Failed(String),
}

/// One HTTPS GET. Implemented over WinHTTP; tests use a fake.
pub trait Http: Send + Sync {
    /// Fetches `url` and calls `sink` with the body chunks, but **only for a 2xx status**;
    /// the body of any other status is dropped. Redirects are followed only to HTTPS URLs on
    /// allowed hosts ([`allowed_host`]). At most `max_bytes` of body are accepted, else
    /// [`HttpError::TooLarge`]. Returns the final status code.
    ///
    /// An `offset` above 0 asks for the body from that byte on (`Range: bytes=<offset>-`). A
    /// server that honours it answers 206 with the rest only; one that does not answers 200
    /// with the whole body, whose first `offset` bytes are then skipped, so `sink` always gets
    /// the body from `offset` on. 416 means the offset is past the end.
    fn get(
        &self,
        url: &str,
        offset: u64,
        max_bytes: u64,
        sink: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> Result<u16, HttpError>;
}

/// Wraps `sink` so the first `skip` bytes are dropped: a server that ignored a range request
/// sends the whole body with 200.
pub(crate) fn skipping<'a>(
    mut skip: u64,
    sink: &'a mut dyn FnMut(&[u8]) -> std::io::Result<()>,
) -> impl FnMut(&[u8]) -> std::io::Result<()> + 'a {
    move |chunk: &[u8]| {
        let drop = usize::try_from(skip.min(chunk.len() as u64)).unwrap_or(chunk.len());
        skip -= drop as u64;
        if drop < chunk.len() {
            sink(&chunk[drop..])
        } else {
            Ok(())
        }
    }
}

/// The default [Http]: no network. Tests and a Runtime that was not wired up use it.
pub struct OfflineHttp;

impl Http for OfflineHttp {
    fn get(
        &self,
        _url: &str,
        _offset: u64,
        _max_bytes: u64,
        _sink: &mut dyn FnMut(&[u8]) -> std::io::Result<()>,
    ) -> Result<u16, HttpError> {
        Err(HttpError::Offline)
    }
}

/// Why an update check or download failed. No variant carries a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    /// Could not reach GitHub.
    Offline,
    /// The TLS handshake failed.
    Tls,
    /// GitHub answered 403 or 429 (rate limit).
    RateLimited,
    /// Any other unexpected HTTP status.
    Http(u16),
    /// The release data is not what GitHub documents (bad JSON, bad tag).
    Malformed,
    /// A newer release exists but lacks the MSI or its `.sha256`.
    MissingAssets,
    /// An asset URL is not the repo's own release-download URL.
    Untrusted,
    /// The MSI has not the size the release says.
    SizeMismatch,
    /// The MSI's SHA-256 is not the published one.
    HashMismatch,
    /// The MSI is not a Peeper package (another UpgradeCode or product name).
    WrongPackage,
    /// The release has no `.minisig` for the MSI (HTTP 404).
    MissingSignature,
    /// The MSI's minisign signature is malformed, made by another key, not for these bytes, or
    /// not for this file. The MSI is deleted.
    BadSignature,
    /// This build has no release public key to check signatures with, so it installs nothing.
    NoReleaseKey,
    /// Saving the file or starting the installer failed.
    Io(String),
}

impl UpdateError {
    /// Whether trying again later may work: the network, a server error, the disk.
    pub fn is_transient(&self) -> bool {
        match self {
            UpdateError::Offline | UpdateError::Tls | UpdateError::Io(_) => true,
            UpdateError::Http(s) => *s >= 500,
            _ => false,
        }
    }

    /// Whether the update was refused for its signature (ADR-0057): retrying gets the same answer,
    /// so the user is shown the reason and sent to the release page instead of a new offer.
    pub fn is_signature_refusal(&self) -> bool {
        matches!(
            self,
            UpdateError::MissingSignature | UpdateError::BadSignature | UpdateError::NoReleaseKey
        )
    }
}

impl From<HttpError> for UpdateError {
    fn from(e: HttpError) -> UpdateError {
        match e {
            HttpError::Offline => UpdateError::Offline,
            HttpError::Tls => UpdateError::Tls,
            HttpError::TooLarge => UpdateError::SizeMismatch,
            HttpError::BadUrl(_) => UpdateError::Untrusted,
            HttpError::Sink(m) | HttpError::Failed(m) => UpdateError::Io(m),
        }
    }
}

/// A downloadable file of a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// A release newer than the running version, with everything needed to install it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// The release notes (markdown source), cut to a displayable length.
    pub notes: String,
    /// The release page, `https://github.com/<repo>/releases/tag/v<version>`.
    pub page_url: String,
    pub msi: Asset,
    pub sha256: Asset,
}

/// What a check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckOutcome {
    /// The newest release is not newer than this build (or is a pre-release).
    UpToDate,
    /// GitHub has no release yet (HTTP 404).
    NoReleases,
    Available(Release),
}

#[derive(Deserialize)]
struct ReleaseJson {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<AssetJson>,
}

#[derive(Deserialize)]
struct AssetJson {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

fn download_url(tag: &str, name: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/{tag}/{name}")
}

/// Asks GitHub for the latest release and compares it with `current`.
pub fn check(http: &dyn Http, current: Version) -> Result<CheckOutcome, UpdateError> {
    let mut body = Vec::new();
    let status = http.get(&latest_url(), 0, MAX_RELEASE_JSON_BYTES, &mut |chunk| {
        body.extend_from_slice(chunk);
        Ok(())
    })?;
    match status {
        200 => {}
        404 => return Ok(CheckOutcome::NoReleases),
        403 | 429 => return Err(UpdateError::RateLimited),
        other => return Err(UpdateError::Http(other)),
    }
    let json: ReleaseJson = serde_json::from_slice(&body).map_err(|_| UpdateError::Malformed)?;
    let (version, pre_tag) = Version::parse(&json.tag_name).ok_or(UpdateError::Malformed)?;
    if json.draft || json.prerelease || pre_tag {
        return Ok(CheckOutcome::UpToDate);
    }
    if version.cmp(&current) != Ordering::Greater {
        return Ok(CheckOutcome::UpToDate);
    }
    let tag = format!("v{version}");
    let msi_name = format!("Peeper-{version}-x64.msi");
    let sha_name = format!("{msi_name}.sha256");
    let find = |name: &str| -> Result<Asset, UpdateError> {
        let a = json
            .assets
            .iter()
            .find(|a| a.name == name)
            .ok_or(UpdateError::MissingAssets)?;
        if a.browser_download_url != download_url(&tag, name) {
            return Err(UpdateError::Untrusted);
        }
        Ok(Asset {
            name: a.name.clone(),
            url: a.browser_download_url.clone(),
            size: a.size,
        })
    };
    let msi = find(&msi_name)?;
    let sha256 = find(&sha_name)?;
    if msi.size == 0 || msi.size > MAX_MSI_BYTES {
        return Err(UpdateError::SizeMismatch);
    }
    let notes: String = json
        .body
        .unwrap_or_default()
        .replace("\r\n", "\n")
        .chars()
        .take(MAX_NOTES_CHARS)
        .collect();
    Ok(CheckOutcome::Available(Release {
        version,
        notes: notes.trim().to_owned(),
        page_url: format!("https://github.com/{REPO}/releases/tag/{tag}"),
        msi,
        sha256,
    }))
}

/// The hash in a `.sha256` file: `<64 hex>` or `<64 hex>  <file name>` (`sha256sum` style).
pub fn parse_sha256(text: &str, file_name: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    let hash = words.next()?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if let Some(name) = words.next()
        && name.trim_start_matches('*') != file_name
    {
        return None;
    }
    if words.next().is_some() {
        return None;
    }
    Some(hash.to_ascii_lowercase())
}

/// A downloaded MSI with the size and SHA-256 it was verified against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedMsi {
    pub path: PathBuf,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
}

/// Downloads the MSI of `release` into `dir` (the staging folder) and returns it once its size
/// and SHA-256 match the release and its minisign signature verifies with `key`. `progress` gets
/// the bytes on disk so far.
///
/// The `.minisig` is fetched first, so a release without one costs no MSI download. It must be
/// the MSI URL plus `.minisig`, which [`check`] already tied to the repo's release.
///
/// The download is resumable: bytes arrive in `<name>.part`, and a later call continues from
/// where the last one stopped (an HTTP range request). A finished, still-valid MSI in `dir` is
/// returned without a download. A size, hash or signature mismatch deletes the file; a network failure
/// keeps the part for the next try. The verified `.minisig` is kept next to the MSI for the update
/// helper. Files of other releases are removed, but never the helper copy or the install report.
pub fn download(
    http: &dyn Http,
    release: &Release,
    dir: &Path,
    key: &PublicKey,
    progress: &mut dyn FnMut(u64),
) -> Result<VerifiedMsi, UpdateError> {
    let io = |e: std::io::Error| UpdateError::Io(e.to_string());
    let mut sha_text = Vec::new();
    let status = http.get(&release.sha256.url, 0, MAX_SHA_BYTES, &mut |chunk| {
        sha_text.extend_from_slice(chunk);
        Ok(())
    })?;
    if status != 200 {
        return Err(UpdateError::Http(status));
    }
    let expected = parse_sha256(&String::from_utf8_lossy(&sha_text), &release.msi.name)
        .ok_or(UpdateError::Malformed)?;
    let signature = fetch_signature(http, release)?;

    let done_name = release.msi.name.clone();
    let part_name = format!("{done_name}.part");
    let sig_name = release_key::signature_name(&done_name);
    // The helper copy may still be running and the report is waiting for the next start.
    clear_dir_except(
        dir,
        &[
            &done_name,
            &part_name,
            &sig_name,
            helper::HELPER_EXE,
            helper::REPORT_FILE,
        ],
    )
    .map_err(io)?;
    fs::create_dir_all(dir).map_err(io)?;
    let msi = VerifiedMsi {
        path: dir.join(&done_name),
        size: release.msi.size,
        sha256: expected,
    };
    if msi.path.exists() && reverify(&msi).is_ok() {
        check_signature(key, &msi.path, &signature, &release.msi.name)?;
        // The helper checks the signature again, over the bytes it then installs.
        fs::write(dir.join(&sig_name), &signature).map_err(io)?;
        progress(msi.size);
        return Ok(msi);
    }
    let part = dir.join(&part_name);
    if let Err(e) = download_to(http, release, &part, &msi.sha256, progress) {
        if !e.is_transient() {
            let _ = fs::remove_file(&part);
        }
        return Err(e);
    }
    check_signature(key, &part, &signature, &release.msi.name)?;
    fs::write(dir.join(&sig_name), &signature).map_err(io)?;
    fs::rename(&part, &msi.path).map_err(io)?;
    Ok(msi)
}

/// Fetches the `.minisig` of the release's MSI. 404 is [`UpdateError::MissingSignature`].
fn fetch_signature(http: &dyn Http, release: &Release) -> Result<String, UpdateError> {
    let url = release_key::signature_name(&release.msi.url);
    let mut text = Vec::new();
    let status = match http.get(&url, 0, release_key::MAX_SIG_BYTES, &mut |chunk| {
        text.extend_from_slice(chunk);
        Ok(())
    }) {
        Err(HttpError::TooLarge) => return Err(UpdateError::BadSignature),
        other => other?,
    };
    match status {
        200 => String::from_utf8(text).map_err(|_| UpdateError::BadSignature),
        404 => Err(UpdateError::MissingSignature),
        other => Err(UpdateError::Http(other)),
    }
}

/// Verifies the file at `path`; a file that fails is deleted.
fn check_signature(
    key: &PublicKey,
    path: &Path,
    signature: &str,
    file_name: &str,
) -> Result<(), UpdateError> {
    let result = release_key::verify_file(key, path, signature, file_name);
    if matches!(result, Err(UpdateError::BadSignature)) {
        let _ = fs::remove_file(path);
    }
    result
}

/// The waits between tries of [`download_with_retry`].
pub const RETRY_DELAYS: [Duration; 3] = [
    Duration::from_secs(15),
    Duration::from_secs(60),
    Duration::from_secs(300),
];

/// [`download`], tried again after each of [`RETRY_DELAYS`] while the failure is transient
/// (offline, a server error, a broken connection). Each try resumes the last one.
pub fn download_with_retry(
    http: &dyn Http,
    release: &Release,
    dir: &Path,
    key: &PublicKey,
    progress: &mut dyn FnMut(u64),
    pause: &dyn Fn(Duration),
) -> Result<VerifiedMsi, UpdateError> {
    let mut delays = RETRY_DELAYS.iter();
    loop {
        match download(http, release, dir, key, progress) {
            Err(e) if e.is_transient() => match delays.next() {
                Some(d) => {
                    tracing::info!(error = ?e, wait_s = d.as_secs(), "update download failed, retrying");
                    pause(*d);
                }
                None => return Err(e),
            },
            other => return other,
        }
    }
}

/// Checks `msi` again right before it is run: the file sits in the data folder and could have
/// changed since the download. A mismatch (or a missing file) deletes it and is an error.
pub fn reverify(msi: &VerifiedMsi) -> Result<(), UpdateError> {
    let result = hash_file(&msi.path).and_then(|(size, hash)| {
        if size != msi.size {
            Err(UpdateError::SizeMismatch)
        } else if hash != msi.sha256 {
            Err(UpdateError::HashMismatch)
        } else {
            Ok(())
        }
    });
    if result.is_err() {
        let _ = fs::remove_file(&msi.path);
    }
    result
}

/// The size and lowercase hex SHA-256 of the file at `path`.
fn hash_file(path: &Path) -> Result<(u64, String), UpdateError> {
    let io = |e: std::io::Error| UpdateError::Io(e.to_string());
    let size = fs::metadata(path).map_err(io)?.len();
    let mut hasher = Sha256::new();
    hash_into(path, &mut hasher).map_err(io)?;
    Ok((size, hex::encode(hasher.finalize())))
}

/// Fetches the MSI into `part`, continuing a part that is already there.
fn download_to(
    http: &dyn Http,
    release: &Release,
    part: &Path,
    expected: &str,
    progress: &mut dyn FnMut(u64),
) -> Result<(), UpdateError> {
    let io = |e: std::io::Error| UpdateError::Io(e.to_string());
    let size = release.msi.size;
    let mut have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    if have >= size {
        have = 0;
    }
    loop {
        let mut hasher = Sha256::new();
        let mut file = if have > 0 {
            hash_into(part, &mut hasher).map_err(io)?;
            fs::OpenOptions::new().append(true).open(part).map_err(io)?
        } else {
            fs::File::create(part).map_err(io)?
        };
        let mut written = have;
        progress(written);
        let status = http.get(&release.msi.url, have, size - have, &mut |chunk| {
            hasher.update(chunk);
            written += chunk.len() as u64;
            file.write_all(chunk)?;
            progress(written);
            Ok(())
        })?;
        if status == 416 && have > 0 {
            // The server says the part is already past the end: start again.
            have = 0;
            continue;
        }
        if status != 200 && status != 206 {
            return Err(UpdateError::Http(status));
        }
        file.flush().map_err(io)?;
        drop(file);
        if written != size {
            return Err(UpdateError::SizeMismatch);
        }
        if hex::encode(hasher.finalize()) != expected {
            return Err(UpdateError::HashMismatch);
        }
        return Ok(());
    }
}

/// Feeds the whole file at `path` into `hasher`.
fn hash_into(path: &Path, hasher: &mut Sha256) -> std::io::Result<()> {
    let mut file = fs::File::open(path)?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = std::io::Read::read(&mut file, &mut buf)?;
        if n == 0 {
            return Ok(());
        }
        hasher.update(&buf[..n]);
    }
}

/// Removes everything inside `dir` except the files named in `keep`. A missing `dir` is fine.
fn clear_dir_except(dir: &Path, keep: &[&str]) -> std::io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries.flatten() {
        if keep.iter().any(|k| entry.file_name() == **k) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
    Ok(())
}

/// The folder downloads go to: `<data dir>\updates`.
pub fn updates_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("updates")
}

/// The version of a staged MSI, from its file name `Peeper-<version>-x64.msi`.
pub fn staged_version(msi: &Path) -> Option<Version> {
    let name = msi.file_name()?.to_str()?;
    let core = name.strip_prefix("Peeper-")?.strip_suffix("-x64.msi")?;
    Version::parse(core).map(|(v, _)| v)
}

/// How long to wait between automatic checks.
pub const CHECK_INTERVAL_SECS: i64 = 6 * 60 * 60;

/// Whether an automatic check is due at `now` (unix seconds). A clock that moved back counts
/// as due.
pub fn check_due(last_check: Option<i64>, now: i64) -> bool {
    match last_check {
        None => true,
        Some(last) => last > now || now - last >= CHECK_INTERVAL_SECS,
    }
}

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
