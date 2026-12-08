//! The Windows side of the update helper: waiting for processes, locking and running the MSI
//! with `msiexec`, starting the detached helper. Also the metered-connection check.

use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INVALID_PARAMETER, HANDLE, WAIT_EVENT, WAIT_OBJECT_0,
};
use windows::Win32::System::ProcessStatus::K32EnumProcesses;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS, GetCurrentProcessId, OpenProcess,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::core::PWSTR;

use super::helper::{HELPER_EXE, HelperOs, Plan, msiexec_path};
use super::release_key::MAX_SIG_BYTES;

/// `FILE_SHARE_READ`: others may read the file, but not write, rename or delete it.
const FILE_SHARE_READ: u32 = 0x0000_0001;

/// Opens `path` for reading with share mode [`FILE_SHARE_READ`] only. While the handle is open,
/// opening the file for writing or deleting fails (also for the user who owns it), but
/// `msiexec` can still read it.
fn open_locked(path: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

/// The real [`HelperOs`].
pub struct WinHelperOs;

/// An open process handle, closed on drop.
struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle came from `OpenProcess` and is closed exactly once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// How the wait for the old Peeper ended. Only a sure exit counts as one: an `OpenProcess`
/// error other than "no such process" (`ERROR_INVALID_PARAMETER`) or any wait result but
/// `WAIT_OBJECT_0` means the process may still be running.
fn exit_outcome(
    open: Result<(), windows::core::Error>,
    wait: Option<WAIT_EVENT>,
) -> Result<(), String> {
    match open {
        Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => Ok(()),
        Err(e) => Err(format!("cannot open the old Peeper process: {e}")),
        Ok(()) => match wait {
            Some(w) if w == WAIT_OBJECT_0 => Ok(()),
            Some(w) => Err(format!(
                "the old Peeper did not exit (wait result {:#x})",
                w.0
            )),
            None => Err("the old Peeper did not exit".into()),
        },
    }
}

/// Whether the image `exe` lies inside `folder`: a case-insensitive prefix match that ends on
/// a path separator, so `D:\Peeper2\x.exe` is not inside `D:\Peeper`.
pub fn inside_folder(exe: &Path, folder: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    let folder = norm(folder);
    let folder = folder.trim_end_matches('\\');
    let exe = norm(exe);
    !folder.is_empty()
        && exe
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('\\') && rest.len() > 1)
}

fn millis(timeout: Duration) -> u32 {
    u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX)
}

/// Every running process id but this one's.
fn process_ids() -> Result<Vec<u32>, String> {
    let mut ids = vec![0u32; 4096];
    loop {
        let mut needed = 0u32;
        let bytes = u32::try_from(ids.len() * 4).unwrap_or(u32::MAX);
        // SAFETY: `ids` has room for `bytes` bytes.
        unsafe { K32EnumProcesses(ids.as_mut_ptr(), bytes, &mut needed) }
            .ok()
            .map_err(|e| format!("cannot list processes: {e}"))?;
        if needed < bytes {
            ids.truncate(needed as usize / 4);
            // SAFETY: plain call.
            let me = unsafe { GetCurrentProcessId() };
            ids.retain(|&id| id != 0 && id != me);
            return Ok(ids);
        }
        ids.resize(ids.len() * 2, 0);
    }
}

/// The image path of `process`.
fn image_path(process: &Process) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32_768];
    let mut len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    // SAFETY: `buf` holds `len` UTF-16 units; `len` is updated to the length written.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    Some(PathBuf::from(OsString::from_wide(&buf[..len as usize])))
}

/// The processes running from inside `folder`, each with its image path.
fn processes_in(folder: &Path) -> Result<Vec<(Process, PathBuf)>, String> {
    let mut found = Vec::new();
    for pid in process_ids()? {
        // SAFETY: plain call; processes we may not open (system ones) are skipped.
        let Ok(handle) = (unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            )
        }) else {
            continue;
        };
        let process = Process(handle);
        if let Some(exe) = image_path(&process)
            && inside_folder(&exe, folder)
        {
            found.push((process, exe));
        }
    }
    Ok(found)
}

/// The Windows system folder (`C:\Windows\System32`), from `GetSystemDirectoryW`.
fn system_directory() -> Option<PathBuf> {
    let mut buf = [0u16; 512];
    // SAFETY: `buf` is a valid buffer; the call returns the length written.
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    (len > 0 && len < buf.len()).then(|| PathBuf::from(OsString::from_wide(&buf[..len])))
}

impl HelperOs for WinHelperOs {
    fn wait_exit(&self, pid: u32, timeout: Duration) -> Result<(), String> {
        // SAFETY: plain call.
        let (open, wait) = match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
            Ok(handle) => {
                let process = Process(handle);
                // SAFETY: `process` holds an open handle with SYNCHRONIZE access.
                let wait = unsafe { WaitForSingleObject(process.0, millis(timeout)) };
                (Ok(()), Some(wait))
            }
            Err(e) => (Err(e), None),
        };
        exit_outcome(open, wait)
    }

    fn wait_folder_idle(&self, folder: &Path, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            let running = processes_in(folder)?;
            if running.is_empty() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                let names: Vec<String> = running
                    .iter()
                    .map(|(_, exe)| exe.display().to_string())
                    .collect();
                return Err(format!(
                    "still running from the install folder: {}",
                    names.join(", ")
                ));
            }
            // Never killed: only waited for, then scanned again (one may have started another).
            for (process, _) in &running {
                let left = deadline.saturating_duration_since(Instant::now());
                // SAFETY: `process` holds an open handle with SYNCHRONIZE access.
                unsafe { WaitForSingleObject(process.0, millis(left)) };
            }
        }
    }

    fn open_msi<'a>(&'a self, path: &Path) -> Result<Box<dyn Read + 'a>, String> {
        open_locked(path)
            .map(|f| Box::new(f) as Box<dyn Read>)
            .map_err(|e| e.to_string())
    }

    fn read_signature(&self, path: &Path) -> Result<String, String> {
        let mut text = String::new();
        fs::File::open(path)
            .and_then(|f| f.take(MAX_SIG_BYTES + 1).read_to_string(&mut text))
            .map_err(|e| e.to_string())?;
        if text.len() as u64 > MAX_SIG_BYTES {
            return Err("the signature file is too large".into());
        }
        Ok(text)
    }

    fn run_msiexec(&self, cmdline: &str) -> Result<u32, String> {
        let msiexec = msiexec_path(system_directory(), std::env::var_os("SystemRoot"))
            .ok_or("cannot find the Windows system folder")?;
        let status = Command::new(msiexec)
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

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, WAIT_FAILED, WAIT_TIMEOUT};

    use super::*;

    #[test]
    fn a_locked_msi_cannot_be_changed_but_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let msi = dir.path().join("Peeper-9.9.9-x64.msi");
        let moved = dir.path().join("moved.msi");
        fs::write(&msi, b"installer").unwrap();
        let mut locked = open_locked(&msi).unwrap();
        assert!(fs::OpenOptions::new().write(true).open(&msi).is_err());
        assert!(fs::remove_file(&msi).is_err());
        assert!(fs::rename(&msi, &moved).is_err());
        // Readers (msiexec) are still let in.
        assert_eq!(fs::read(&msi).unwrap(), b"installer");
        let mut bytes = Vec::new();
        locked.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"installer");
        drop(locked);
        fs::remove_file(&msi).unwrap();
    }

    #[test]
    fn a_signature_file_is_read_up_to_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        let sig = dir.path().join("a.msi.minisig");
        fs::write(&sig, "untrusted comment: x").unwrap();
        assert_eq!(
            WinHelperOs.read_signature(&sig).unwrap(),
            "untrusted comment: x"
        );
        fs::write(&sig, vec![b'a'; MAX_SIG_BYTES as usize + 1]).unwrap();
        assert!(WinHelperOs.read_signature(&sig).is_err());
        assert!(
            WinHelperOs
                .read_signature(&dir.path().join("none"))
                .is_err()
        );
    }

    #[test]
    fn only_a_sure_exit_counts_as_exited() {
        let gone = windows::core::Error::from_hresult(ERROR_INVALID_PARAMETER.to_hresult());
        let denied = windows::core::Error::from_hresult(ERROR_ACCESS_DENIED.to_hresult());
        assert_eq!(exit_outcome(Err(gone), None), Ok(()));
        assert!(exit_outcome(Err(denied), None).is_err());
        assert_eq!(exit_outcome(Ok(()), Some(WAIT_OBJECT_0)), Ok(()));
        assert!(exit_outcome(Ok(()), Some(WAIT_TIMEOUT)).is_err());
        assert!(exit_outcome(Ok(()), Some(WAIT_FAILED)).is_err());
    }

    #[test]
    fn only_images_inside_the_install_folder_count() {
        let folder = Path::new(r"D:\My Apps\Peeper\");
        assert!(inside_folder(
            Path::new(r"d:\my apps\peeper\bridges\bridge.exe"),
            folder
        ));
        assert!(inside_folder(
            Path::new(r"D:\My Apps\Peeper\mediamtx.exe"),
            folder
        ));
        // A MediaMTX elsewhere, a sibling folder with the same prefix, the folder itself.
        assert!(!inside_folder(Path::new(r"C:\Tools\mediamtx.exe"), folder));
        assert!(!inside_folder(
            Path::new(r"D:\My Apps\Peeper2\peeper.exe"),
            folder
        ));
        assert!(!inside_folder(Path::new(r"D:\My Apps\Peeper"), folder));
        assert!(!inside_folder(Path::new(r"D:\x.exe"), Path::new("")));
    }
}
