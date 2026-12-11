//! The Windows calls behind [`super::SystemProbe`].
#![allow(unsafe_code)] // GlobalMemoryStatusEx / GetDiskFreeSpaceExW / GetSystemPowerStatus.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::PCWSTR;

/// `ACLineStatus` value for "running on battery".
const AC_OFFLINE: u8 = 0;

/// Installed physical memory in bytes.
pub fn total_ram_bytes() -> Option<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is a live, writable MEMORYSTATUSEX whose `dwLength` is set as the API
    // requires.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys)
}

/// Free bytes the current user can use on the drive that holds `dir`. A folder that does not
/// exist yet counts through its nearest existing parent.
pub fn free_disk_bytes(dir: &Path) -> Option<u64> {
    let existing = dir.ancestors().find(|p| p.is_dir())?;
    let wide: Vec<u16> = existing
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a live NUL-terminated UTF-16 string for the whole call, and `free` is a
    // live writable u64; the other two outputs are optional and passed as `None`.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// True when Windows says the PC runs on battery. An unknown state or a failed call counts as
/// mains power: the build is only delayed on a clear "battery".
pub fn on_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a live, writable SYSTEM_POWER_STATUS.
    let read = unsafe { GetSystemPowerStatus(&mut status) };
    read.is_ok() && status.ACLineStatus == AC_OFFLINE
}
