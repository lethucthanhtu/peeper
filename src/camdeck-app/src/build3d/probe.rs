//! Measuring this PC for the gate. The trait is the seam: tests and the UI lane can swap in a
//! fixed machine; [`SystemProbe`] asks Windows.

use std::path::Path;

use super::gate::Machine;

mod win;

/// What could not be measured. The caller should treat the build as unavailable, not guess.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProbeError {
    /// The processor count was not available.
    #[error("the number of processors could not be read")]
    Cpus,
    /// The installed memory could not be read.
    #[error("the installed memory could not be read")]
    Memory,
    /// The free disk space could not be read.
    #[error("the free disk space could not be read")]
    Disk,
}

/// Measures a [`Machine`].
pub trait MachineProbe: Send + Sync {
    /// Measures this PC. `data_dir` is where the build writes; its drive's free space counts.
    fn machine(&self, data_dir: &Path) -> Result<Machine, ProbeError>;
}

/// The real probe: the standard library for processors, Windows for the rest.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemProbe;

impl MachineProbe for SystemProbe {
    fn machine(&self, data_dir: &Path) -> Result<Machine, ProbeError> {
        let logical_cpus = std::thread::available_parallelism()
            .ok()
            .and_then(|n| u32::try_from(n.get()).ok())
            .ok_or(ProbeError::Cpus)?;
        Ok(Machine {
            logical_cpus,
            total_ram_bytes: total_ram(win::installed_ram_kb(), win::visible_ram_bytes())
                .ok_or(ProbeError::Memory)?,
            free_disk_bytes: win::free_disk_bytes(data_dir).ok_or(ProbeError::Disk)?,
            on_battery: runs_on_battery(win::power_status()),
        })
    }
}

/// Installed memory in bytes: the size of the fitted modules when Windows reports it, else the
/// memory Windows can use. The second leaves out what the firmware and a shared GPU reserve, so
/// an 8 GB laptop would read as 7.4 GB and miss the 8 GB minimum.
fn total_ram(installed_kb: Option<u64>, visible_bytes: Option<u64>) -> Option<u64> {
    installed_kb
        .filter(|&kb| kb > 0)
        .and_then(|kb| kb.checked_mul(1024))
        .or(visible_bytes)
}

/// The two fields of the Windows power status the gate reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PowerStatus {
    /// `ACLineStatus`: 0 offline, 1 online, 255 unknown.
    ac_line: u8,
    /// `BatteryFlag`: bit flags; 128 means no system battery, 255 unknown.
    battery_flag: u8,
}

/// `ACLineStatus` for "not on mains power".
const AC_OFFLINE: u8 = 0;
/// `BatteryFlag` bit for "no system battery".
const NO_BATTERY: u8 = 128;
/// `BatteryFlag` for "status unknown".
const BATTERY_UNKNOWN: u8 = 255;

/// True only when a battery is present and mains power is off. A desktop or a VM has no
/// battery and often reports the AC line as offline, so it must never count as on battery;
/// an unknown state or a failed call counts as mains power too.
fn runs_on_battery(status: Option<PowerStatus>) -> bool {
    status.is_some_and(|s| {
        s.ac_line == AC_OFFLINE
            && s.battery_flag != BATTERY_UNKNOWN
            && s.battery_flag & NO_BATTERY == 0
    })
}

#[cfg(test)]
mod tests;
