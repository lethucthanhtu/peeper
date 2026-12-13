//! A helper launcher that also keeps a CPU clock on the helper it starts.
//!
//! The helper's Job holds one process, so that process's CPU time is the Job's CPU time.

use std::io;
use std::sync::Mutex;
use std::time::Duration;

use camdeck_app::build3d::Launcher;
use camdeck_app::perf::cpu::ProcessClock;
use camdeck_bridge::host::spawner::Child;

/// Wraps a launcher and opens a [`ProcessClock`] on the process it starts.
pub struct ClockedLauncher<L> {
    inner: L,
    clock: Mutex<Option<ProcessClock>>,
}

impl<L: Launcher> ClockedLauncher<L> {
    /// Wraps `inner`.
    pub fn new(inner: L) -> Self {
        Self {
            inner,
            clock: Mutex::new(None),
        }
    }

    /// CPU time of the last started helper so far; `None` when none started or it could not
    /// be read. The clock keeps the process object open, so this works after the helper ended.
    pub fn cpu_time(&self) -> Option<Duration> {
        let clock = self.clock.lock().ok()?;
        clock.as_ref()?.cpu_time().ok()
    }
}

impl<L: Launcher> Launcher for ClockedLauncher<L> {
    fn launch(&self, args: &[String], memory_mb: u32) -> io::Result<Child> {
        let child = self.inner.launch(args, memory_mb)?;
        let opened = ProcessClock::open(child.handle.pid());
        if let Err(e) = &opened {
            eprintln!("map_eval: cannot read the helper's CPU time: {e}");
        }
        if let Ok(mut slot) = self.clock.lock() {
            *slot = opened.ok();
        }
        Ok(child)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoStart;

    impl Launcher for NoStart {
        fn launch(&self, _: &[String], _: u32) -> io::Result<Child> {
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
    }

    #[test]
    fn a_failed_start_has_no_cpu_time() {
        let launcher = ClockedLauncher::new(NoStart);
        assert!(launcher.launch(&[], 64).is_err());
        assert_eq!(launcher.cpu_time(), None);
    }
}
