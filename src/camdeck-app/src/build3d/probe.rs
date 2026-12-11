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
            total_ram_bytes: win::total_ram_bytes().ok_or(ProbeError::Memory)?,
            free_disk_bytes: win::free_disk_bytes(data_dir).ok_or(ProbeError::Disk)?,
            on_battery: win::on_battery(),
        })
    }
}

#[cfg(test)]
mod tests;
