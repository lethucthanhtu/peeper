//! The Windows calls behind [`super::SystemProbe`].
#![allow(unsafe_code)] // Memory, disk and power status calls into kernel32.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{
    GetPhysicallyInstalledSystemMemory, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::core::PCWSTR;

use super::PowerStatus;

/// Physically installed memory in KB, as the firmware's memory tables list it.
pub fn installed_ram_kb() -> Option<u64> {
    let mut kb = 0u64;
    // SAFETY: `kb` is a live, writable u64 for the whole call.
    unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) }.ok()?;
    Some(kb)
}

/// Physical memory Windows can use, in bytes (installed memory minus what is reserved).
pub fn visible_ram_bytes() -> Option<u64> {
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

/// The power status, or `None` when Windows could not read it.
pub fn power_status() -> Option<PowerStatus> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a live, writable SYSTEM_POWER_STATUS.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    Some(PowerStatus {
        ac_line: status.ACLineStatus,
        battery_flag: status.BatteryFlag,
    })
}
