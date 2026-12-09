//! The update helper: a second mode of `peeper.exe` (`--apply-update`) that installs a
//! downloaded MSI after Peeper has closed, then starts Peeper again (ADR-0039).
//!
//! Peeper copies its own exe to the staging folder and starts the copy detached, then quits.
//! The copy waits for the old process and for any process still running from the install
//! folder (the bridges) to exit, then opens the MSI with a handle that lets nobody write,
//! rename or delete it, checks those bytes once more against the published SHA-256 and the
//! pinned minisign key (ADR-0057), and runs `msiexec` (by its absolute path) silently with a log
//! file while that handle stays open. It writes a one-line-per-field report for the next start
//! and launches `peeper.exe` from the install folder. A failed MSI rolls back, so the same path
//! starts the old version, which shows the report.
//!
//! The helper has no tracing subscriber, so whatever goes wrong is written into the report
//! (`error=`) for the app to log.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use minisign_verify::PublicKey;
use sha2::{Digest, Sha256};

use super::{Version, release_key};

/// The first argument that selects helper mode.
pub const APPLY_UPDATE_ARG: &str = "--apply-update";
/// The helper's file name inside the staging folder.
pub const HELPER_EXE: &str = "peeper-update-helper.exe";
/// The report file inside the staging folder.
pub const REPORT_FILE: &str = "install-result.txt";
/// How long the helper waits for the old Peeper to exit (bridges get 5 s to stop).
pub const WAIT_FOR_EXIT: Duration = Duration::from_secs(60);
/// How long the helper then waits for processes still running from the install folder.
pub const WAIT_FOR_FOLDER: Duration = Duration::from_secs(30);

/// Everything the helper needs, passed on its command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub msi: PathBuf,
    /// The MSI's `.minisig`, already verified by the app; the helper checks it again.
    pub sig: PathBuf,
    /// The install folder (`INSTALLFOLDER`); `peeper.exe` is started from here afterwards.
    pub folder: PathBuf,
    /// The process id of the Peeper that is closing.
    pub wait_pid: u32,
    /// The verbose `msiexec` log.
    pub log: PathBuf,
    pub report: PathBuf,
    pub version: Version,
    /// The SHA-256 the MSI was verified against (lowercase hex); the helper checks it again.
    pub sha256: String,
}

impl Plan {
    /// The helper's command line, after the exe.
    pub fn args(&self) -> Vec<OsString> {
        let mut out: Vec<OsString> = vec![APPLY_UPDATE_ARG.into()];
        let mut pair = |k: &str, v: &OsStr| {
            out.push(k.into());
            out.push(v.to_owned());
        };
        pair("--msi", self.msi.as_os_str());
        pair("--sig", self.sig.as_os_str());
        pair("--folder", self.folder.as_os_str());
        pair("--pid", OsStr::new(&self.wait_pid.to_string()));
        pair("--log", self.log.as_os_str());
        pair("--report", self.report.as_os_str());
        pair("--version", OsStr::new(&self.version.to_string()));
        pair("--sha256", OsStr::new(&self.sha256));
        out
    }

    /// Reads [`Plan::args`] back (without the exe). `None` when anything is missing or wrong.
    pub fn parse(args: &[OsString]) -> Option<Plan> {
        let (first, rest) = args.split_first()?;
        if first != APPLY_UPDATE_ARG || rest.len() % 2 != 0 {
            return None;
        }
        let get = |key: &str| {
            rest.chunks(2)
                .find(|kv| kv[0] == key)
                .map(|kv| kv[1].clone())
        };
        let text = |key: &str| get(key).and_then(|v| v.into_string().ok());
        Some(Plan {
            msi: get("--msi")?.into(),
            sig: get("--sig")?.into(),
            folder: get("--folder")?.into(),
            wait_pid: text("--pid")?.parse().ok()?,
            log: get("--log")?.into(),
            report: get("--report")?.into(),
            version: Version::parse(&text("--version")?)?.0,
            sha256: text("--sha256").filter(|h| is_sha256(h))?,
        })
    }
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The absolute path of `msiexec.exe`: `<system dir>\msiexec.exe`, else
/// `%SystemRoot%\System32\msiexec.exe`. Never the bare name: the helper runs from the
/// user-writable staging folder, and a search by name could pick up a planted copy. `None`
/// when neither is known.
pub fn msiexec_path(system_dir: Option<PathBuf>, system_root: Option<OsString>) -> Option<PathBuf> {
    let system_dir = system_dir.filter(|d| is_absolute(d)).or_else(|| {
        let root = PathBuf::from(system_root?);
        is_absolute(&root).then(|| root.join("System32"))
    })?;
    Some(system_dir.join("msiexec.exe"))
}

/// A Windows absolute path (`X:\...` or `\\server\...`), checked as text so tests on any
/// platform agree.
fn is_absolute(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let b = text.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
        || text.starts_with("\\\\")
}

/// The `msiexec` command line: silent, no reboot, verbose log, into `plan.folder`. A per-user
/// MSI needs no elevation, and its MajorUpgrade replaces the installed version.
pub fn msiexec_cmdline(plan: &Plan) -> String {
    let folder = plan.folder.to_string_lossy();
    // A backslash before the closing quote would escape it, so the quoted value has none;
    // Windows Installer adds it. A drive root has no spaces and goes unquoted.
    let trimmed = folder.trim_end_matches('\\');
    let folder_arg = if trimmed.ends_with(':') {
        format!("{trimmed}\\")
    } else {
        format!("\"{trimmed}\"")
    };
    format!(
        "/i \"{}\" /qn /norestart /l*v \"{}\" INSTALLFOLDER={folder_arg}",
        plan.msi.display(),
        plan.log.display(),
    )
}

/// How an install ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallResult {
    Installed,
    /// Installed, but `msiexec` asked for a restart (exit code 3010) to finish.
    RestartNeeded,
    /// A process from the install folder (a bridge) did not exit; nothing was installed.
    FolderBusy,
    /// The MSI no longer matches the published SHA-256 or fails the minisign signature check.
    Unverified,
    /// The old Peeper did not exit in time; nothing was installed.
    StillRunning,
    /// `msiexec` ended with this code (the MSI rolled back).
    Failed(u32),
    /// `msiexec` could not be started.
    NotStarted,
}

impl InstallResult {
    fn as_text(&self) -> String {
        match self {
            InstallResult::Installed => "ok".into(),
            InstallResult::RestartNeeded => "restart".into(),
            InstallResult::FolderBusy => "folder-busy".into(),
            InstallResult::Unverified => "unverified".into(),
            InstallResult::StillRunning => "still-running".into(),
            InstallResult::Failed(code) => format!("code:{code}"),
            InstallResult::NotStarted => "not-started".into(),
        }
    }

    fn from_text(text: &str) -> Option<InstallResult> {
        Some(match text {
            "ok" => InstallResult::Installed,
            "restart" => InstallResult::RestartNeeded,
            "folder-busy" => InstallResult::FolderBusy,
            "unverified" => InstallResult::Unverified,
            "still-running" => InstallResult::StillRunning,
            "not-started" => InstallResult::NotStarted,
            other => InstallResult::Failed(other.strip_prefix("code:")?.parse().ok()?),
        })
    }
}

/// What the helper left for the next start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallReport {
    pub version: Version,
    pub result: InstallResult,
    pub log: PathBuf,
    /// What went wrong inside the helper, if anything (one line, for the app's log).
    pub error: Option<String>,
}

impl InstallReport {
    fn to_text(&self) -> String {
        let mut text = format!(
            "version={}\nresult={}\nlog={}\n",
            self.version,
            self.result.as_text(),
            self.log.display()
        );
        if let Some(e) = &self.error {
            let one_line: String = e
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            text.push_str(&format!("error={one_line}\n"));
        }
        text
    }

    fn parse(text: &str) -> Option<InstallReport> {
        let field = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
                .map(str::trim)
        };
        Some(InstallReport {
            version: Version::parse(field("version")?)?.0,
            result: InstallResult::from_text(field("result")?)?,
            log: PathBuf::from(field("log")?),
            error: field("error").map(str::to_owned),
        })
    }
}

/// Reads and deletes the helper's report in `updates_dir`, if there is one.
pub fn take_install_report(updates_dir: &Path) -> Option<InstallReport> {
    let path = updates_dir.join(REPORT_FILE);
    let text = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    InstallReport::parse(&text)
}

/// What the helper does to the system. The Windows one is `WinHelperOs`; tests use a fake.
pub trait HelperOs {
    /// Waits until process `pid` has exited. `Err` when it still runs after `timeout` or its
    /// state cannot be read: anything but a sure exit counts as "not exited".
    fn wait_exit(&self, pid: u32, timeout: Duration) -> Result<(), String>;
    /// Waits until no process whose image lies inside `folder` runs any more (the bridges of
    /// the old Peeper hold files there). Never kills anything; processes elsewhere, such as a
    /// MediaMTX outside the folder, are ignored. `Err` names what still runs after `timeout`.
    fn wait_folder_idle(&self, folder: &Path, timeout: Duration) -> Result<(), String>;
    /// Opens the MSI for reading so that nobody can write, rename or delete it while the
    /// returned reader lives (on Windows: share mode `FILE_SHARE_READ` only). The helper checks
    /// these bytes and keeps the reader until `msiexec` has exited, so what runs is what was
    /// checked.
    fn open_msi<'a>(&'a self, path: &Path) -> Result<Box<dyn Read + 'a>, String>;
    /// The text of the `.minisig` at `path`, at most [`release_key::MAX_SIG_BYTES`] long.
    fn read_signature(&self, path: &Path) -> Result<String, String>;
    /// Runs `msiexec <cmdline>` (by its absolute path) and returns its exit code.
    fn run_msiexec(&self, cmdline: &str) -> Result<u32, String>;
    fn launch(&self, exe: &Path) -> Result<(), String>;
    fn write_report(&self, path: &Path, text: &str) -> Result<(), String>;
}

/// Every step up to `msiexec`; `Err` carries the result and why. `key` is the pinned release key.
fn install(
    plan: &Plan,
    os: &dyn HelperOs,
    key: Option<&PublicKey>,
) -> Result<InstallResult, (InstallResult, String)> {
    let unverified = |e: String| (InstallResult::Unverified, e);
    os.wait_exit(plan.wait_pid, WAIT_FOR_EXIT)
        .map_err(|e| (InstallResult::StillRunning, e))?;
    os.wait_folder_idle(&plan.folder, WAIT_FOR_FOLDER)
        .map_err(|e| (InstallResult::FolderBusy, e))?;
    let key = key.ok_or_else(|| unverified("this build has no release signing key".into()))?;
    let sig_text = os
        .read_signature(&plan.sig)
        .map_err(|e| unverified(format!("cannot read the MSI signature: {e}")))?;
    let sig = release_key::decode(&sig_text)
        .map_err(|_| unverified("the MSI signature file is not a minisign signature".into()))?;
    let file_name = plan
        .msi
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| unverified("the MSI path has no file name".into()))?;
    // Checked right before the run, over the bytes of a handle that keeps the file from being
    // changed until `msiexec` is done: it sits in a user-writable folder.
    let mut msi = os
        .open_msi(&plan.msi)
        .map_err(|e| unverified(format!("cannot open the MSI: {e}")))?;
    let mut hashing = HashingReader {
        inner: &mut msi,
        hasher: Sha256::new(),
    };
    let signature = release_key::verify_reader(key, &mut hashing, &sig, file_name);
    // The signature check stops early on a bad signature; the hash still covers every byte.
    io::copy(&mut hashing, &mut io::sink())
        .map_err(|e| unverified(format!("cannot read the MSI: {e}")))?;
    let hash = hex::encode(hashing.hasher.finalize());
    if !hash.eq_ignore_ascii_case(&plan.sha256) {
        return Err(unverified(
            "the MSI does not match the published SHA-256".into(),
        ));
    }
    signature.map_err(|e| {
        unverified(format!(
            "the MSI signature does not verify with the release key: {e:?}"
        ))
    })?;
    let result = match os.run_msiexec(&msiexec_cmdline(plan)) {
        Ok(0) => Ok(InstallResult::Installed),
        // 3010: installed, Windows must restart to finish.
        Ok(3010) => Ok(InstallResult::RestartNeeded),
        Ok(code) => Ok(InstallResult::Failed(code)),
        Err(e) => Err((
            InstallResult::NotStarted,
            format!("cannot start msiexec: {e}"),
        )),
    };
    // Only now may the MSI change again.
    drop(msi);
    result
}

/// A reader that feeds every byte it passes on into a SHA-256.
struct HashingReader<'a> {
    inner: &'a mut dyn Read,
    hasher: Sha256,
}

impl Read for HashingReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
}

/// The helper's whole job. The report is written whatever happens. `key` is the pinned release
/// key ([`release_key::pinned`]); without one nothing is installed.
pub fn run(plan: &Plan, os: &dyn HelperOs, key: Option<&PublicKey>) -> InstallResult {
    let (result, error) = match install(plan, os, key) {
        Ok(r) => (r, None),
        Err((r, e)) => (r, Some(e)),
    };
    let report = InstallReport {
        version: plan.version,
        result: result.clone(),
        log: plan.log.clone(),
        error,
    };
    // Nothing else could record a failure: the helper has no log of its own.
    let _ = os.write_report(&plan.report, &report.to_text());
    // The old Peeper is still open when it did not exit: starting another would only focus it.
    if result != InstallResult::StillRunning {
        let _ = os.launch(&plan.folder.join("peeper.exe"));
    }
    result
}

/// Removes staged files of versions that are not newer than `current` (an installed update,
/// the helper, a stale report), keeping a download of a newer version for reuse.
pub fn clear_stale(updates_dir: &Path, current: Version) {
    let Ok(entries) = fs::read_dir(updates_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let newer = name
            .strip_prefix("Peeper-")
            .and_then(|r| r.split_once("-x64.msi"))
            .and_then(|(v, _)| Version::parse(v))
            .is_some_and(|(v, pre)| !pre && v > current);
        if !newer {
            let path = entry.path();
            let _ = if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::release_key::test_keys::TestKey;
    use super::*;

    const MSI: &[u8] = b"MSI bytes of 0.4.0";
    const MSI_NAME: &str = "Peeper-0.4.0-x64.msi";

    /// One TEST-ONLY key pair for these tests.
    fn key() -> &'static TestKey {
        static KEY: std::sync::OnceLock<TestKey> = std::sync::OnceLock::new();
        KEY.get_or_init(TestKey::new)
    }

    fn sha_of(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap().0
    }

    fn plan() -> Plan {
        Plan {
            msi: r"D:\P\data\updates\Peeper-0.4.0-x64.msi".into(),
            sig: r"D:\P\data\updates\Peeper-0.4.0-x64.msi.minisig".into(),
            folder: r"D:\My Apps\Peeper".into(),
            wait_pid: 4242,
            log: r"D:\P\data\logs\update-0.4.0.log".into(),
            report: r"D:\P\data\updates\install-result.txt".into(),
            version: v("0.4.0"),
            sha256: sha_of(MSI),
        }
    }

    #[test]
    fn a_plan_survives_its_command_line() {
        assert_eq!(Plan::parse(&plan().args()), Some(plan()));
        let mut broken = plan().args();
        broken.truncate(5);
        assert_eq!(Plan::parse(&broken), None);
        assert_eq!(Plan::parse(&["--other".into()]), None);
        // The hash must be there and look like one.
        let mut bad = plan();
        bad.sha256 = "not-a-hash".into();
        assert_eq!(Plan::parse(&bad.args()), None);
        // So must the signature path.
        let args: Vec<OsString> = plan().args();
        let at = args.iter().position(|a| a == "--sig").unwrap();
        let mut no_sig = args.clone();
        no_sig.drain(at..at + 2);
        assert_eq!(Plan::parse(&no_sig), None);
    }

    #[test]
    fn msiexec_runs_from_the_system_folder_by_absolute_path() {
        assert_eq!(
            msiexec_path(Some(r"C:\Windows\system32".into()), Some("D:\\Win".into())),
            Some(PathBuf::from(r"C:\Windows\system32\msiexec.exe"))
        );
        assert_eq!(
            msiexec_path(None, Some(r"D:\Win".into())),
            Some(PathBuf::from(r"D:\Win\System32\msiexec.exe"))
        );
        // A relative answer is never used: it would resolve against the staging folder.
        assert_eq!(
            msiexec_path(Some("system32".into()), Some("Win".into())),
            None
        );
        assert_eq!(msiexec_path(None, None), None);
    }

    #[test]
    fn msiexec_is_silent_logged_and_targets_the_folder() {
        assert_eq!(
            msiexec_cmdline(&plan()),
            r#"/i "D:\P\data\updates\Peeper-0.4.0-x64.msi" /qn /norestart /l*v "D:\P\data\logs\update-0.4.0.log" INSTALLFOLDER="D:\My Apps\Peeper""#
        );
        let mut root = plan();
        root.folder = r"E:\".into();
        assert!(msiexec_cmdline(&root).ends_with(r"INSTALLFOLDER=E:\"));
    }

    struct FakeOs {
        exits: bool,
        busy: Option<String>,
        /// The bytes the locked MSI handle reads.
        msi: Vec<u8>,
        /// The `.minisig` text, or `None` when it cannot be read.
        sig: Option<String>,
        code: Option<u32>,
        log: RefCell<Vec<String>>,
        report: RefCell<Option<String>>,
    }

    impl Default for FakeOs {
        fn default() -> FakeOs {
            FakeOs {
                exits: true,
                busy: None,
                msi: MSI.to_vec(),
                sig: Some(key().sign(MSI, MSI_NAME)),
                code: Some(0),
                log: RefCell::default(),
                report: RefCell::default(),
            }
        }
    }

    /// The fake's locked MSI: logs "unlock" when the helper lets go of it.
    struct Locked<'a> {
        bytes: io::Cursor<Vec<u8>>,
        log: &'a RefCell<Vec<String>>,
    }

    impl Read for Locked<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.bytes.read(buf)
        }
    }

    impl Drop for Locked<'_> {
        fn drop(&mut self) {
            self.log.borrow_mut().push("unlock".into());
        }
    }

    impl HelperOs for FakeOs {
        fn wait_exit(&self, pid: u32, _timeout: Duration) -> Result<(), String> {
            self.log.borrow_mut().push(format!("wait {pid}"));
            if self.exits {
                Ok(())
            } else {
                Err("OpenProcess failed: access denied".into())
            }
        }

        fn wait_folder_idle(&self, folder: &Path, _timeout: Duration) -> Result<(), String> {
            self.log
                .borrow_mut()
                .push(format!("idle {}", folder.display()));
            self.busy.clone().map_or(Ok(()), Err)
        }

        fn open_msi<'a>(&'a self, _path: &Path) -> Result<Box<dyn Read + 'a>, String> {
            self.log.borrow_mut().push("lock".into());
            Ok(Box::new(Locked {
                bytes: io::Cursor::new(self.msi.clone()),
                log: &self.log,
            }))
        }

        fn read_signature(&self, path: &Path) -> Result<String, String> {
            assert_eq!(path, plan().sig);
            self.sig.clone().ok_or_else(|| "not found".to_owned())
        }

        fn run_msiexec(&self, _cmdline: &str) -> Result<u32, String> {
            self.log.borrow_mut().push("msiexec".into());
            self.code.ok_or_else(|| "missing".to_owned())
        }

        fn launch(&self, exe: &Path) -> Result<(), String> {
            self.log
                .borrow_mut()
                .push(format!("launch {}", exe.display()));
            Ok(())
        }

        fn write_report(&self, _path: &Path, text: &str) -> Result<(), String> {
            *self.report.borrow_mut() = Some(text.to_owned());
            Ok(())
        }
    }

    fn os(exits: bool, code: Option<u32>) -> FakeOs {
        FakeOs {
            exits,
            code,
            ..FakeOs::default()
        }
    }

    /// [`run`] with the test key pinned.
    fn run_signed(fake: &FakeOs) -> InstallResult {
        run(&plan(), fake, Some(&key().public()))
    }

    fn report_of(fake: &FakeOs) -> InstallReport {
        InstallReport::parse(fake.report.borrow().as_deref().unwrap()).unwrap()
    }

    /// A refusal: Unverified, msiexec never ran, the old Peeper is started again.
    fn assert_refused(fake: &FakeOs, result: InstallResult, error_has: &str) {
        assert_eq!(result, InstallResult::Unverified);
        assert!(!fake.log.borrow().iter().any(|l| l == "msiexec"));
        assert!(fake.log.borrow().last().unwrap().starts_with("launch"));
        let report = report_of(fake);
        assert_eq!(report.result, InstallResult::Unverified);
        let error = report.error.unwrap();
        assert!(error.contains(error_has), "{error}");
    }

    #[test]
    fn a_good_install_relaunches_and_reports_ok() {
        let fake = os(true, Some(0));
        assert_eq!(run_signed(&fake), InstallResult::Installed);
        assert_eq!(
            *fake.log.borrow(),
            [
                "wait 4242",
                r"idle D:\My Apps\Peeper",
                "lock",
                "msiexec",
                // The MSI stays locked until msiexec is done with it.
                "unlock",
                r"launch D:\My Apps\Peeper\peeper.exe"
            ]
        );
        let report = InstallReport::parse(fake.report.borrow().as_deref().unwrap()).unwrap();
        assert_eq!(report.result, InstallResult::Installed);
        assert_eq!(report.version, v("0.4.0"));
        assert_eq!(report.error, None);
    }

    #[test]
    fn exit_code_3010_reports_a_restart() {
        let fake = os(true, Some(3010));
        assert_eq!(run_signed(&fake), InstallResult::RestartNeeded);
        let report = InstallReport::parse(fake.report.borrow().as_deref().unwrap()).unwrap();
        assert_eq!(report.result, InstallResult::RestartNeeded);
        assert!(fake.log.borrow().last().unwrap().starts_with("launch"));
    }

    #[test]
    fn a_busy_install_folder_is_not_touched() {
        let fake = FakeOs {
            busy: Some(r"still running: D:\My Apps\Peeper\bridges\x.exe".into()),
            ..os(true, Some(0))
        };
        assert_eq!(run_signed(&fake), InstallResult::FolderBusy);
        assert!(!fake.log.borrow().iter().any(|l| l == "msiexec"));
        let report = InstallReport::parse(fake.report.borrow().as_deref().unwrap()).unwrap();
        assert_eq!(report.result, InstallResult::FolderBusy);
        assert!(report.error.unwrap().contains("bridges"));
        // The old Peeper has closed, so it is started again.
        assert!(fake.log.borrow().last().unwrap().starts_with("launch"));
    }

    #[test]
    fn a_changed_msi_is_not_run() {
        // Changed after the app checked it, before the helper locked it.
        let changed = FakeOs {
            msi: b"MSI bytes of 0.4.0, changed".to_vec(),
            ..FakeOs::default()
        };
        assert_refused(&changed, run_signed(&changed), "SHA-256");
        // The lock is let go again.
        assert!(changed.log.borrow().iter().any(|l| l == "unlock"));
    }

    #[test]
    fn a_bad_signature_is_unverified_and_msiexec_never_runs() {
        // Signed by another key, though the bytes match the published SHA-256.
        let other_key = FakeOs {
            sig: Some(TestKey::new().sign(MSI, MSI_NAME)),
            ..FakeOs::default()
        };
        assert_refused(&other_key, run_signed(&other_key), "signature");

        // A signature of other bytes.
        let other_bytes = FakeOs {
            sig: Some(key().sign(b"other bytes", MSI_NAME)),
            ..FakeOs::default()
        };
        assert_refused(&other_bytes, run_signed(&other_bytes), "signature");

        // A good signature of an older MSI, served under this name.
        let renamed = FakeOs {
            sig: Some(key().sign(MSI, "Peeper-0.3.0-x64.msi")),
            ..FakeOs::default()
        };
        assert_refused(&renamed, run_signed(&renamed), "signature");

        let garbage = FakeOs {
            sig: Some("not a signature".into()),
            ..FakeOs::default()
        };
        assert_refused(&garbage, run_signed(&garbage), "signature");

        let missing = FakeOs {
            sig: None,
            ..FakeOs::default()
        };
        assert_refused(&missing, run_signed(&missing), "signature");
    }

    #[test]
    fn without_a_pinned_key_nothing_is_installed() {
        let fake = FakeOs::default();
        let result = run(&plan(), &fake, None);
        assert_refused(&fake, result, "signing key");
    }

    #[test]
    fn a_failed_install_still_relaunches_the_old_version_and_reports() {
        let fake = os(true, Some(1603));
        assert_eq!(run_signed(&fake), InstallResult::Failed(1603));
        assert_eq!(fake.log.borrow().len(), 6);
        let report = InstallReport::parse(fake.report.borrow().as_deref().unwrap()).unwrap();
        assert_eq!(report.result, InstallResult::Failed(1603));
        assert_eq!(
            report.log,
            PathBuf::from(r"D:\P\data\logs\update-0.4.0.log")
        );

        let fake = os(true, None);
        assert_eq!(run_signed(&fake), InstallResult::NotStarted);
        assert_eq!(fake.log.borrow().len(), 6);
        let report = InstallReport::parse(fake.report.borrow().as_deref().unwrap()).unwrap();
        assert!(report.error.unwrap().contains("msiexec"));
    }

    #[test]
    fn a_peeper_that_never_closes_is_not_updated() {
        // Also when the old process cannot even be opened: that is not proof it exited.
        let fake = os(false, Some(0));
        assert_eq!(run_signed(&fake), InstallResult::StillRunning);
        assert_eq!(*fake.log.borrow(), ["wait 4242"]);
        let report = InstallReport::parse(fake.report.borrow().as_deref().unwrap()).unwrap();
        assert_eq!(report.result, InstallResult::StillRunning);
        assert!(report.error.unwrap().contains("OpenProcess"));
    }

    #[test]
    fn the_report_is_read_once() {
        let dir = tempfile::tempdir().unwrap();
        let report = InstallReport {
            version: v("0.4.0"),
            result: InstallResult::Failed(1618),
            log: r"D:\x.log".into(),
            error: Some("two\nlines".into()),
        };
        fs::write(dir.path().join(REPORT_FILE), report.to_text()).unwrap();
        let read = take_install_report(dir.path()).unwrap();
        assert_eq!(read.error.as_deref(), Some("two lines"));
        assert_eq!(read.result, report.result);
        assert_eq!(take_install_report(dir.path()), None);
        fs::write(dir.path().join(REPORT_FILE), "garbage").unwrap();
        assert_eq!(take_install_report(dir.path()), None);
    }

    #[test]
    fn stale_staging_goes_and_a_newer_download_stays() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "Peeper-0.3.0-x64.msi",
            "Peeper-0.4.0-x64.msi",
            "Peeper-0.5.0-x64.msi.part",
            "Peeper-0.5.0-x64.msi.minisig",
            "Peeper-0.3.0-x64.msi.minisig",
            HELPER_EXE,
            "junk.txt",
        ] {
            fs::write(dir.path().join(name), b"x").unwrap();
        }
        clear_stale(dir.path(), v("0.4.0"));
        let mut left: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            ["Peeper-0.5.0-x64.msi.minisig", "Peeper-0.5.0-x64.msi.part"]
        );
        clear_stale(&dir.path().join("missing"), v("0.4.0"));
    }
}
