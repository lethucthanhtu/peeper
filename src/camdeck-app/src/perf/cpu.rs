//! CPU time of another process, for `map_eval --budget` (ADR-0073, plan P0.7).
//!
//! The build helper runs alone in its Job (one active process), so its process CPU time is
//! the Job's CPU time. The handle stays open after the helper exits, so the time can be read
//! once the build is over.

use std::io;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// A query handle on one process that reads its user plus kernel CPU time.
#[derive(Debug)]
pub struct ProcessClock {
    handle: HANDLE,
}

// SAFETY: a process handle is a kernel object reference, usable from any thread.
unsafe impl Send for ProcessClock {}

impl ProcessClock {
    /// Opens process `pid` for time queries.
    pub fn open(pid: u32) -> io::Result<Self> {
        // SAFETY: plain Win32 call; the returned handle is owned by `Self` and closed on drop.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map_err(io::Error::from)?;
        Ok(Self { handle })
    }

    /// User plus kernel CPU time the process used so far (or in total, once it exited).
    pub fn cpu_time(&self) -> io::Result<Duration> {
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        // SAFETY: `self.handle` is open with query rights; all four pointers reference live,
        // writable FILETIME locals.
        unsafe {
            GetProcessTimes(
                self.handle,
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .map_err(io::Error::from)?;
        Ok(filetime_span(kernel) + filetime_span(user))
    }
}

impl Drop for ProcessClock {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess and is closed exactly once here.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

/// A FILETIME used as a span (100 ns units).
fn filetime_span(t: FILETIME) -> Duration {
    let ticks = (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Duration::from_nanos(ticks.saturating_mul(100))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_filetime_span_is_in_100_ns_units() {
        let t = FILETIME {
            dwLowDateTime: 15_000_000,
            dwHighDateTime: 0,
        };
        assert_eq!(filetime_span(t), Duration::from_millis(1_500));
    }

    #[test]
    fn this_process_used_some_cpu_time() {
        let clock = ProcessClock::open(std::process::id()).unwrap();
        // The clock advances once per scheduler tick (about 15.6 ms), so a short burn can miss it.
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut x = 0u64;
        while clock.cpu_time().unwrap() == Duration::ZERO && Instant::now() < deadline {
            for i in 0..2_000_000u64 {
                x = x.wrapping_mul(31).wrapping_add(i);
            }
            std::hint::black_box(x);
        }
        assert!(clock.cpu_time().unwrap() > Duration::ZERO);
    }

    #[test]
    fn a_missing_process_is_an_error() {
        // Process ids are multiples of 4; 3 is never a live process.
        assert!(ProcessClock::open(3).is_err());
    }
}
