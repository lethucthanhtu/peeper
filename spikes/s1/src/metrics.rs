//! Process and tile metrics.
use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

/// Per-tile counters shared by the RTSP pump, the decode thread and the UI.
#[derive(Default, Debug)]
pub struct TileStats {
    pub aus_received: AtomicU64,
    pub aus_skipped: AtomicU64,
    pub frames_decoded: AtomicU64,
    pub frames_dropped_slot: AtomicU64,
    pub frames_dropped_nobuf: AtomicU64,
    pub decode_errors: AtomicU64,
    pub copy_nanos: AtomicU64,
    pub first_frame_at: OnceLock<Instant>,
}

/// A snapshot of process memory counters, in bytes.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct MemSample {
    pub private_ws: u64,
    pub working_set: u64,
    pub private_usage: u64,
}

/// Reads the current process's memory counters via `GetProcessMemoryInfo`.
pub fn mem_sample() -> anyhow::Result<MemSample> {
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;

    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size,
        ..Default::default()
    };
    // SAFETY: `counters` is a valid, fully-sized out-parameter for this call;
    // `GetCurrentProcess` returns a pseudo-handle that needs no closing.
    unsafe {
        let handle = GetCurrentProcess();
        GetProcessMemoryInfo(handle, std::ptr::addr_of_mut!(counters) as *mut _, size)?;
    }
    Ok(MemSample {
        private_ws: counters.PrivateWorkingSetSize as u64,
        working_set: counters.WorkingSetSize as u64,
        private_usage: counters.PrivateUsage as u64,
    })
}

/// Converts a byte count to mebibytes (1 MiB = 1,048,576 bytes).
pub fn mib(bytes: u64) -> f64 {
    bytes as f64 / 1_048_576.0
}

/// Returns the number of logical cores available to this process.
pub fn logical_cores() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1)
}

/// Tracks process CPU time between samples to compute a Task-Manager-style
/// CPU percentage (normalized by `logical_cores()`).
pub struct CpuClock {
    last_cpu_100ns: u64,
    last_instant: Instant,
}

fn filetime_to_u64(ft: windows::Win32::Foundation::FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

/// Reads the current process's kernel+user CPU time, in 100ns units.
fn process_cpu_100ns() -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: all four out-parameters are valid, stack-allocated `FILETIME`
    // values; `GetCurrentProcess` returns a pseudo-handle that needs no closing.
    unsafe {
        let handle = GetCurrentProcess();
        let _ = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
    }
    filetime_to_u64(kernel) + filetime_to_u64(user)
}

impl CpuClock {
    /// Starts a new clock, capturing the current CPU time and instant as the
    /// baseline for the first `sample()` call.
    pub fn start() -> Self {
        Self {
            last_cpu_100ns: process_cpu_100ns(),
            last_instant: Instant::now(),
        }
    }

    /// Returns the CPU usage percentage since the previous `sample()` call
    /// (or since `start()`), normalized by `logical_cores()` (Task Manager
    /// style, i.e. 100% means all cores are fully busy).
    pub fn sample(&mut self) -> f64 {
        let now_cpu = process_cpu_100ns();
        let now_instant = Instant::now();

        let cpu_delta_100ns = now_cpu.saturating_sub(self.last_cpu_100ns);
        let wall_delta = now_instant.duration_since(self.last_instant);

        self.last_cpu_100ns = now_cpu;
        self.last_instant = now_instant;

        let wall_100ns = wall_delta.as_nanos() as f64 / 100.0;
        if wall_100ns <= 0.0 {
            return 0.0;
        }

        let raw_pct = (cpu_delta_100ns as f64 / wall_100ns) * 100.0;
        raw_pct / logical_cores() as f64
    }
}

/// Returns the first hardware (non-software) DXGI adapter's current local
/// (VRAM) video memory usage, in bytes, via
/// `IDXGIAdapter3::QueryVideoMemoryInfo(0, LOCAL)`.
///
/// Skips adapters flagged `DXGI_ADAPTER_FLAG_SOFTWARE` or with vendor id
/// `0x1414` (Microsoft, i.e. WARP/Basic Render Driver).
pub fn gpu_local_usage_bytes() -> Option<u64> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
        DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory1,
    };

    use windows::core::Interface;

    const MICROSOFT_VENDOR_ID: u32 = 0x1414;

    // SAFETY: `CreateDXGIFactory1` has no preconditions beyond a valid
    // out-pointer, which the `windows` binding supplies via its return type.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1().ok()? };

    let mut index = 0u32;
    loop {
        // SAFETY: `factory` is a valid, live `IDXGIFactory1`; `EnumAdapters1`
        // is safe to call repeatedly until it reports no more adapters.
        let adapter = match unsafe { factory.EnumAdapters1(index) } {
            Ok(adapter) => adapter,
            Err(_) => return None,
        };
        index += 1;

        // SAFETY: `adapter` was just returned as a live object.
        let desc = match unsafe { adapter.GetDesc1() } {
            Ok(desc) => desc,
            Err(_) => continue,
        };

        let is_software = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
        let is_microsoft = desc.VendorId == MICROSOFT_VENDOR_ID;
        if is_software || is_microsoft {
            continue;
        }

        let adapter3: IDXGIAdapter3 = match adapter.cast() {
            Ok(a) => a,
            Err(_) => continue,
        };

        // SAFETY: `adapter3` is a valid, live `IDXGIAdapter3`; `0` is a valid
        // node index for a non-linked-display-adapter configuration.
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        let queried =
            unsafe { adapter3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) };
        if queried.is_err() {
            continue;
        }

        return Some(info.CurrentUsage);
    }
}

/// Milliseconds elapsed since this process was created, via `GetProcessTimes`'
/// creation `FILETIME` compared against the current system time.
pub fn ms_since_process_creation() -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: all four out-parameters are valid, stack-allocated `FILETIME`
    // values; `GetCurrentProcess` returns a pseudo-handle that needs no closing.
    unsafe {
        let handle = GetCurrentProcess();
        let _ = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
    }
    // `Win32_System_SystemInformation` is not enabled, so derive "now" from
    // `SystemTime`: FILETIME counts 100ns ticks since 1601-01-01 UTC, which is
    // 11_644_473_600 s before the Unix epoch.
    const UNIX_EPOCH_AS_FILETIME_SECS: u64 = 11_644_473_600;
    let since_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let now_100ns = (UNIX_EPOCH_AS_FILETIME_SECS + since_unix.as_secs()) * 10_000_000
        + u64::from(since_unix.subsec_nanos()) / 100;

    let creation_100ns = filetime_to_u64(creation);
    now_100ns.saturating_sub(creation_100ns) / 10_000
}

/// A simple latency histogram recorded in whole microseconds.
#[derive(Default, Debug)]
pub struct LatencyHist {
    samples_us: Vec<u32>,
}

impl LatencyHist {
    /// Creates an empty histogram.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one latency sample, truncated to whole microseconds.
    pub fn record(&mut self, d: Duration) {
        self.samples_us.push(d.as_micros() as u32);
    }

    /// Returns the number of recorded samples.
    pub fn len(&self) -> usize {
        self.samples_us.len()
    }

    /// Returns `true` if no samples have been recorded.
    pub fn is_empty(&self) -> bool {
        self.samples_us.is_empty()
    }

    /// Returns the nearest-rank percentile (`p` in `0..=100`), in
    /// milliseconds, or `None` if no samples were recorded.
    pub fn percentile_ms(&self, p: f64) -> Option<f64> {
        if self.samples_us.is_empty() {
            return None;
        }
        let mut sorted = self.samples_us.clone();
        sorted.sort_unstable();
        let n = sorted.len();
        // Nearest-rank: rank = ceil(p / 100 * n), clamped to [1, n].
        let rank = ((p / 100.0) * n as f64).ceil() as i64;
        let rank = rank.clamp(1, n as i64) as usize;
        let value_us = sorted[rank - 1];
        Some(value_us as f64 / 1_000.0)
    }

    /// Returns the maximum recorded latency in milliseconds, or `None` if no
    /// samples were recorded.
    pub fn max_ms(&self) -> Option<f64> {
        self.samples_us.iter().max().map(|&v| v as f64 / 1_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mem_sample_is_sane() {
        let sample = mem_sample().expect("mem_sample should succeed");
        assert!(sample.private_ws > 0, "private_ws should be > 0");
        assert!(
            sample.private_ws <= sample.working_set,
            "private_ws ({}) should be <= working_set ({})",
            sample.private_ws,
            sample.working_set
        );
    }

    #[test]
    fn allocation_raises_private_ws() {
        let before = mem_sample().expect("mem_sample should succeed");

        const SIZE: usize = 64 * 1024 * 1024;
        let mut buf: Vec<u8> = vec![0u8; SIZE];
        // Touch every page so the OS actually commits+faults it in.
        let page = 4096;
        let mut i = 0;
        while i < buf.len() {
            buf[i] = 1;
            i += page;
        }
        // Make sure the compiler doesn't optimize the buffer away.
        std::hint::black_box(&buf);

        let after = mem_sample().expect("mem_sample should succeed");

        let delta = after.private_ws.saturating_sub(before.private_ws);
        const MIN_DELTA: u64 = 60 * 1024 * 1024;
        assert!(
            delta >= MIN_DELTA,
            "private_ws delta {} bytes ({:.1} MiB) should be >= 60 MiB (before={}, after={})",
            delta,
            mib(delta),
            before.private_ws,
            after.private_ws
        );
        std::hint::black_box(&buf);
    }

    #[test]
    fn cpu_clock_sees_busy_loop() {
        let mut clock = CpuClock::start();

        let start = Instant::now();
        let mut x: u64 = 0;
        while start.elapsed() < Duration::from_millis(300) {
            x = x.wrapping_add(1);
        }
        std::hint::black_box(x);

        let pct = clock.sample();
        // A quarter core: parallel tests (D3D11 decode) can preempt the busy thread.
        let threshold = 100.0 / logical_cores() as f64 * 0.25;
        assert!(
            pct > threshold,
            "cpu sample {:.2}% should be > threshold {:.2}% (logical_cores={})",
            pct,
            threshold,
            logical_cores()
        );
    }

    #[test]
    fn latency_percentiles_nearest_rank() {
        let mut hist = LatencyHist::new();
        for ms in 1..=100u64 {
            hist.record(Duration::from_millis(ms));
        }
        assert_eq!(hist.len(), 100);
        assert_eq!(hist.percentile_ms(50.0), Some(50.0));
        assert_eq!(hist.percentile_ms(95.0), Some(95.0));
        assert_eq!(hist.max_ms(), Some(100.0));

        let empty = LatencyHist::new();
        assert_eq!(empty.percentile_ms(50.0), None);
        assert_eq!(empty.max_ms(), None);
    }

    #[test]
    fn process_age_is_positive() {
        assert!(ms_since_process_creation() > 0);
    }
}
