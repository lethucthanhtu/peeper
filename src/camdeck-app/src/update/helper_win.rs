//! The Windows side of the update helper: waiting for a process, running `msiexec`, starting
//! the detached helper. Also the metered-connection check.

use std::fs;
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS, OpenProcess, PROCESS_SYNCHRONIZE,
    WaitForSingleObject,
};

use super::helper::{HELPER_EXE, HelperOs, Plan};

/// The real [`HelperOs`].
pub struct WinHelperOs;

impl HelperOs for WinHelperOs {
    fn wait_exit(&self, pid: u32, timeout: Duration) -> bool {
        // SAFETY: plain call; a failure means the process is already gone.
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
            return true;
        };
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: `handle` is an open process handle, closed right after.
        let exited = unsafe { WaitForSingleObject(handle, ms) } == WAIT_OBJECT_0;
        // SAFETY: closed exactly once.
        unsafe {
            let _ = CloseHandle(handle);
        }
        exited
    }

    fn run_msiexec(&self, cmdline: &str) -> Result<u32, String> {
        let status = Command::new("msiexec")
            .raw_arg(cmdline)
            .status()
            .map_err(|e| e.to_string())?;
        // msiexec codes are small and positive; a missing code means it was killed.
        Ok(status.code().map_or(u32::MAX, |c| c as u32))
    }

    fn launch(&self, exe: &Path) -> Result<(), String> {
        let mut cmd = Command::new(exe);
        if let Some(dir) = exe.parent() {
            cmd.current_dir(dir);
        }
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    }

    fn write_report(&self, path: &Path, text: &str) -> Result<(), String> {
        fs::write(path, text).map_err(|e| e.to_string())
    }
}

/// Copies `exe` (the running Peeper) into `updates_dir` and starts the copy detached with
/// `plan`. The copy runs outside the install folder, so `msiexec` can replace `peeper.exe`.
pub fn spawn_helper(exe: &Path, updates_dir: &Path, plan: &Plan) -> std::io::Result<()> {
    let helper = updates_dir.join(HELPER_EXE);
    fs::copy(exe, &helper)?;
    Command::new(&helper)
        .args(plan.args())
        .current_dir(updates_dir)
        .creation_flags(DETACHED_PROCESS.0 | CREATE_NEW_PROCESS_GROUP.0)
        .spawn()
        .map(|_| ())
}

/// Whether the internet connection is metered (a data plan, roaming, or over its limit).
/// Unknown counts as not metered.
pub fn metered_connection() -> bool {
    let cost =
        NetworkInformation::GetInternetConnectionProfile().and_then(|p| p.GetConnectionCost());
    let Ok(cost) = cost else {
        return false;
    };
    let plan = cost.NetworkCostType().unwrap_or(NetworkCostType::Unknown);
    plan == NetworkCostType::Fixed
        || plan == NetworkCostType::Variable
        || cost.Roaming().unwrap_or(false)
        || cost.OverDataLimit().unwrap_or(false)
}
