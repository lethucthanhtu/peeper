//! Whether this PC may run the 3D build, and with what budget (ADR-0073, plan P0.5).
//!
//! Pure: the numbers come from a [`Machine`] that [`crate::build3d::probe`] measures. A PC below
//! a hard minimum is refused, a laptop on battery is asked to wait, and the rest get a
//! [`Profile`]. None of the outcomes touch the 2D map: every explanation says so.

use std::fmt;

use camdeck_pano::protocol::build3d::Resolution;

/// One gigabyte as memory and disks are sold: 10^9 bytes. Windows reports a PC sold with "8 GB"
/// as a little under 8 GiB of physical memory, so a binary unit would refuse it.
const GB: u64 = 1_000_000_000;

/// The fewest logical processors a PC may have.
pub const MIN_LOGICAL_CPUS: u32 = 4;
/// The least total memory a PC may have.
pub const MIN_RAM_BYTES: u64 = 8 * GB;
/// The least free disk space a PC may have where the build writes.
pub const MIN_FREE_DISK_BYTES: u64 = 3 * GB;
/// The most logical processors of a low-core PC (4 to 7): two threads, half resolution.
pub const LOW_CORE_MAX: u32 = 7;
/// Worker threads of a low-core PC.
pub const LOW_CORE_THREADS: u32 = 2;
/// Worker threads of every PC with more than [`LOW_CORE_MAX`] processors; the helper's own cap.
pub const FULL_THREADS: u32 = 4;

/// What the owner is told with every refusal or delay.
const KEEPS_2D: &str = "The 2D map stays available and your edits still work.";

/// What this PC has, as measured by the probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Machine {
    /// Logical processors.
    pub logical_cpus: u32,
    /// Installed memory in bytes.
    pub total_ram_bytes: u64,
    /// Free disk space in bytes where the build writes its files.
    pub free_disk_bytes: u64,
    /// True when the PC runs on its battery.
    pub on_battery: bool,
}

/// The budget a build is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    /// Worker threads the helper may use.
    pub threads: u32,
    /// The image resolution of the build's stages.
    pub resolution: Resolution,
}

/// Why this PC can never run the build as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Fewer logical processors than [`MIN_LOGICAL_CPUS`].
    TooFewCpus {
        /// What the PC has.
        have: u32,
        /// What the build needs.
        need: u32,
    },
    /// Less memory than [`MIN_RAM_BYTES`].
    TooLittleRam {
        /// Bytes the PC has.
        have: u64,
        /// Bytes the build needs.
        need: u64,
    },
    /// Less free disk space than [`MIN_FREE_DISK_BYTES`].
    TooLittleDisk {
        /// Free bytes the PC has.
        have: u64,
        /// Free bytes the build needs.
        need: u64,
    },
}

/// Why the build should wait, though this PC could run it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deferral {
    /// The PC is on battery; the build works the processor hard for a long time.
    OnBattery,
}

/// What the gate says about a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    /// The build may start with this budget.
    Ready(Profile),
    /// This PC is below a hard minimum.
    Refused(Refusal),
    /// The PC could run it, but not now.
    Deferred(Deferral),
}

/// Judges `machine`: hard minimums first (processors, memory, disk), then the battery, then the
/// profile by processor count.
pub fn assess(machine: &Machine) -> Readiness {
    if machine.logical_cpus < MIN_LOGICAL_CPUS {
        return Readiness::Refused(Refusal::TooFewCpus {
            have: machine.logical_cpus,
            need: MIN_LOGICAL_CPUS,
        });
    }
    if machine.total_ram_bytes < MIN_RAM_BYTES {
        return Readiness::Refused(Refusal::TooLittleRam {
            have: machine.total_ram_bytes,
            need: MIN_RAM_BYTES,
        });
    }
    if machine.free_disk_bytes < MIN_FREE_DISK_BYTES {
        return Readiness::Refused(Refusal::TooLittleDisk {
            have: machine.free_disk_bytes,
            need: MIN_FREE_DISK_BYTES,
        });
    }
    if machine.on_battery {
        return Readiness::Deferred(Deferral::OnBattery);
    }
    Readiness::Ready(if machine.logical_cpus <= LOW_CORE_MAX {
        Profile {
            threads: LOW_CORE_THREADS,
            resolution: Resolution::Half,
        }
    } else {
        Profile {
            threads: FULL_THREADS,
            resolution: Resolution::Full,
        }
    })
}

/// Bytes as gigabytes for a sentence, without a trailing `.0`.
fn gb(bytes: u64) -> String {
    let value = bytes as f64 / GB as f64;
    if (value - value.round()).abs() < 0.05 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TooFewCpus { have, need } => write!(
                f,
                "The 3D map needs at least {need} processor cores; this PC has {have}. {KEEPS_2D}"
            ),
            Self::TooLittleRam { have, need } => write!(
                f,
                "The 3D map needs at least {} GB of memory; this PC has {} GB. {KEEPS_2D}",
                gb(need),
                gb(have)
            ),
            Self::TooLittleDisk { have, need } => write!(
                f,
                "The 3D map needs at least {} GB of free disk space; this PC has {} GB free. \
                 {KEEPS_2D}",
                gb(need),
                gb(have)
            ),
        }
    }
}

impl fmt::Display for Deferral {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OnBattery => write!(
                f,
                "The 3D map build waits until this PC is plugged in, because it works the \
                 processor hard for a long time. {KEEPS_2D}"
            ),
        }
    }
}

#[cfg(test)]
mod tests;
