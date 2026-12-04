//! The update helper: a second mode of `peeper.exe` (`--apply-update`) that installs a
//! downloaded MSI after Peeper has closed, then starts Peeper again (ADR-0035).
//!
//! Peeper copies its own exe to the staging folder and starts the copy detached, then quits.
//! The copy waits for the old process to exit, runs `msiexec` silently with a log file,
//! writes a one-line-per-field report for the next start, and launches `peeper.exe` from the
//! install folder. A failed MSI rolls back, so the same path starts the old version, which
//! shows the report.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::Version;

/// The first argument that selects helper mode.
pub const APPLY_UPDATE_ARG: &str = "--apply-update";
/// The helper's file name inside the staging folder.
pub const HELPER_EXE: &str = "peeper-update-helper.exe";
/// The report file inside the staging folder.
pub const REPORT_FILE: &str = "install-result.txt";
/// How long the helper waits for the old Peeper to exit (bridges get 5 s to stop).
pub const WAIT_FOR_EXIT: Duration = Duration::from_secs(60);

/// Everything the helper needs, passed on its command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub msi: PathBuf,
    /// The install folder (`INSTALLFOLDER`); `peeper.exe` is started from here afterwards.
    pub folder: PathBuf,
    /// The process id of the Peeper that is closing.
    pub wait_pid: u32,
    /// The verbose `msiexec` log.
    pub log: PathBuf,
    pub report: PathBuf,
    pub version: Version,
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
        pair("--folder", self.folder.as_os_str());
        pair("--pid", OsStr::new(&self.wait_pid.to_string()));
        pair("--log", self.log.as_os_str());
        pair("--report", self.report.as_os_str());
        pair("--version", OsStr::new(&self.version.to_string()));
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
            folder: get("--folder")?.into(),
            wait_pid: text("--pid")?.parse().ok()?,
            log: get("--log")?.into(),
            report: get("--report")?.into(),
            version: Version::parse(&text("--version")?)?.0,
        })
    }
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
            InstallResult::StillRunning => "still-running".into(),
            InstallResult::Failed(code) => format!("code:{code}"),
            InstallResult::NotStarted => "not-started".into(),
        }
    }

    fn from_text(text: &str) -> Option<InstallResult> {
        Some(match text {
            "ok" => InstallResult::Installed,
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
}

impl InstallReport {
    fn to_text(&self) -> String {
        format!(
            "version={}\nresult={}\nlog={}\n",
            self.version,
            self.result.as_text(),
            self.log.display()
        )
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
    /// Waits until process `pid` has exited; `false` when it is still running after `timeout`.
    fn wait_exit(&self, pid: u32, timeout: Duration) -> bool;
    /// Runs `msiexec <cmdline>` and returns its exit code.
    fn run_msiexec(&self, cmdline: &str) -> Result<u32, String>;
    fn launch(&self, exe: &Path) -> Result<(), String>;
    fn write_report(&self, path: &Path, text: &str) -> Result<(), String>;
}

/// The helper's whole job. Every step is logged; the report is written whatever happens.
pub fn run(plan: &Plan, os: &dyn HelperOs) -> InstallResult {
    let result = if !os.wait_exit(plan.wait_pid, WAIT_FOR_EXIT) {
        InstallResult::StillRunning
    } else {
        match os.run_msiexec(&msiexec_cmdline(plan)) {
            // 3010: installed, a reboot would finish some other product's work.
            Ok(0 | 3010) => InstallResult::Installed,
            Ok(code) => InstallResult::Failed(code),
            Err(e) => {
                tracing::error!(error = %e, "cannot start msiexec");
                InstallResult::NotStarted
            }
        }
    };
    tracing::info!(result = ?result, version = %plan.version, "update install finished");
    let report = InstallReport {
        version: plan.version,
        result: result.clone(),
        log: plan.log.clone(),
    };
    if let Err(e) = os.write_report(&plan.report, &report.to_text()) {
        tracing::error!(error = %e, "cannot write the update report");
    }
    // The old Peeper is still open when it did not exit: starting another would only focus it.
    if result != InstallResult::StillRunning
        && let Err(e) = os.launch(&plan.folder.join("peeper.exe"))
    {
        tracing::error!(error = %e, "cannot start Peeper after the update");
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

    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap().0
    }

    fn plan() -> Plan {
        Plan {
            msi: r"D:\P\data\updates\Peeper-0.4.0-x64.msi".into(),
            folder: r"D:\My Apps\Peeper".into(),
            wait_pid: 4242,
            log: r"D:\P\data\logs\update-0.4.0.log".into(),
            report: r"D:\P\data\updates\install-result.txt".into(),
            version: v("0.4.0"),
        }
    }

    #[test]
    fn a_plan_survives_its_command_line() {
        assert_eq!(Plan::parse(&plan().args()), Some(plan()));
        let mut broken = plan().args();
        broken.truncate(5);
        assert_eq!(Plan::parse(&broken), None);
        assert_eq!(Plan::parse(&["--other".into()]), None);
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

    #[derive(Default)]
    struct FakeOs {
        exits: bool,
        code: Option<u32>,
        log: RefCell<Vec<String>>,
        report: RefCell<Option<String>>,
    }

    impl HelperOs for FakeOs {
        fn wait_exit(&self, pid: u32, _timeout: Duration) -> bool {
            self.log.borrow_mut().push(format!("wait {pid}"));
            self.exits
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

    #[test]
    fn a_good_install_relaunches_and_reports_ok() {
        let fake = os(true, Some(0));
        assert_eq!(run(&plan(), &fake), InstallResult::Installed);
        assert_eq!(
            *fake.log.borrow(),
            [
                "wait 4242",
                "msiexec",
                r"launch D:\My Apps\Peeper\peeper.exe"
            ]
        );
        let report = InstallReport::parse(fake.report.borrow().as_deref().unwrap()).unwrap();
        assert_eq!(report.result, InstallResult::Installed);
        assert_eq!(report.version, v("0.4.0"));
        assert_eq!(
            run(&plan(), &os(true, Some(3010))),
            InstallResult::Installed
        );
    }

    #[test]
    fn a_failed_install_still_relaunches_the_old_version_and_reports() {
        let fake = os(true, Some(1603));
        assert_eq!(run(&plan(), &fake), InstallResult::Failed(1603));
        assert_eq!(fake.log.borrow().len(), 3);
        let report = InstallReport::parse(fake.report.borrow().as_deref().unwrap()).unwrap();
        assert_eq!(report.result, InstallResult::Failed(1603));
        assert_eq!(
            report.log,
            PathBuf::from(r"D:\P\data\logs\update-0.4.0.log")
        );

        let fake = os(true, None);
        assert_eq!(run(&plan(), &fake), InstallResult::NotStarted);
        assert_eq!(fake.log.borrow().len(), 3);
    }

    #[test]
    fn a_peeper_that_never_closes_is_not_updated() {
        let fake = os(false, Some(0));
        assert_eq!(run(&plan(), &fake), InstallResult::StillRunning);
        assert_eq!(*fake.log.borrow(), ["wait 4242"]);
        assert!(
            fake.report
                .borrow()
                .as_deref()
                .unwrap()
                .contains("still-running")
        );
    }

    #[test]
    fn the_report_is_read_once() {
        let dir = tempfile::tempdir().unwrap();
        let report = InstallReport {
            version: v("0.4.0"),
            result: InstallResult::Failed(1618),
            log: r"D:\x.log".into(),
        };
        fs::write(dir.path().join(REPORT_FILE), report.to_text()).unwrap();
        assert_eq!(take_install_report(dir.path()), Some(report));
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
        assert_eq!(left, ["Peeper-0.5.0-x64.msi.part"]);
        clear_stale(&dir.path().join("missing"), v("0.4.0"));
    }
}
