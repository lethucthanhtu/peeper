//! Shared D3D11 device lifetime and loss handling (arch section 4.8).
//!
//! One [`DeviceManager`] per process holds the GPU device and its generation. A device
//! loss (reported by a decoder or found by [`DeviceManager::housekeeping`]) drops the
//! device, broadcasts [`GpuStatus::Lost`] and starts recovery: three tries 1 s apart, then
//! [`GpuStatus::CpuFallback`] with one retry every 60 s. Timing uses `tokio::time`.

use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use camdeck_core::error::Error;
use camdeck_core::sync::lock;
use tokio::runtime::Handle;
use tokio::sync::watch;

/// Device recreation attempts after a loss before falling back to the CPU path.
pub const RECOVERY_TRIES: u32 = 3;
/// Pause between two recreation attempts.
pub const RECOVERY_SPACING: Duration = Duration::from_secs(1);
/// Retry interval while on the CPU fallback.
pub const FALLBACK_RETRY: Duration = Duration::from_secs(60);
/// How often the owner should call [`DeviceManager::housekeeping`] while a hw stream is open.
pub const HOUSEKEEPING_INTERVAL: Duration = Duration::from_secs(2);

/// Creates GPU devices. The real one is `d3d::D3d11Factory`.
pub trait DeviceFactory: Send + Sync {
    fn create(&self) -> Result<Arc<dyn GpuDevice>, Error>;
}

/// A created GPU device.
pub trait GpuDevice: Send + Sync {
    /// `GetDeviceRemovedReason` as an HRESULT; `None` while the device is healthy.
    fn removed_reason(&self) -> Option<i32>;

    /// The raw D3D11 device (a cloned COM pointer) for the hardware decoder.
    /// `None` for fakes and test doubles.
    fn d3d11_device(&self) -> Option<windows::Win32::Graphics::Direct3D11::ID3D11Device> {
        None
    }

    /// The device was asked to use a specific adapter that is not present any more, so it
    /// sits on the default one. `false` for fakes and when no adapter was chosen.
    fn preferred_adapter_missing(&self) -> bool {
        false
    }
}

/// What the hardware path can use right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GpuStatus {
    /// A device of this generation is available.
    Ok(u64),
    /// The device was lost; recovery is running.
    Lost,
    /// Recovery failed (or the first creation failed): every stream uses the CPU path.
    CpuFallback,
}

struct Inner {
    device: Option<(Arc<dyn GpuDevice>, u64)>,
    generation: u64,
    recovering: bool,
}

/// Owns the process-wide GPU device (arch section 4.8).
pub struct DeviceManager {
    factory: Arc<dyn DeviceFactory>,
    inner: Mutex<Inner>,
    status: watch::Sender<GpuStatus>,
    rt: Handle,
    me: Weak<DeviceManager>,
}

impl DeviceManager {
    /// Creates the first device right away. Must be called inside a tokio runtime: recovery
    /// runs as tasks on it, so [`Self::report_lost`] works from any thread (decoder threads
    /// too). Do not construct it when the CPU path is forced: then no device is ever created.
    pub fn new(factory: Arc<dyn DeviceFactory>) -> Arc<Self> {
        let me = Arc::new_cyclic(|me| Self {
            factory,
            inner: Mutex::new(Inner {
                device: None,
                generation: 0,
                recovering: false,
            }),
            status: watch::channel(GpuStatus::CpuFallback).0,
            rt: Handle::current(),
            me: me.clone(),
        });
        if !me.try_create() {
            let mut inner = me.lock();
            inner.recovering = true;
            drop(inner);
            me.status.send_replace(GpuStatus::CpuFallback);
            me.rt.spawn(recover(me.me.clone(), Recovery::FallbackOnly));
        }
        me
    }

    /// The current device and its generation; `None` while lost or on the CPU fallback.
    pub fn device(&self) -> Option<(Arc<dyn GpuDevice>, u64)> {
        self.lock().device.clone()
    }

    /// A decoder saw `DXGI_ERROR_DEVICE_REMOVED`/`RESET` (or a hw error followed by a
    /// removed reason) on generation `generation`. Stale generations are ignored.
    pub fn report_lost(&self, generation: u64) {
        let mut inner = self.lock();
        if !matches!(inner.device, Some((_, g)) if g == generation) {
            return;
        }
        inner.device = None;
        let start = !inner.recovering;
        inner.recovering = true;
        drop(inner);
        tracing::warn!(generation, "GPU device lost; recreating it");
        self.status.send_replace(GpuStatus::Lost);
        if start {
            self.rt.spawn(recover(self.me.clone(), Recovery::Full));
        }
    }

    /// Checks the device for removal. Call every [`HOUSEKEEPING_INTERVAL`] while any hw
    /// stream is open, and once on resume from sleep.
    pub fn housekeeping(&self) {
        let Some((device, generation)) = self.device() else {
            return;
        };
        if let Some(reason) = device.removed_reason() {
            tracing::warn!(
                generation,
                reason = format_args!("{reason:#010x}"),
                "GPU device removed"
            );
            self.report_lost(generation);
        }
    }

    /// Status changes for tiles on the hardware path.
    pub fn subscribe(&self) -> watch::Receiver<GpuStatus> {
        self.status.subscribe()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        lock(&self.inner)
    }

    /// One creation attempt; on success installs the device as the next generation.
    fn try_create(&self) -> bool {
        match self.factory.create() {
            Ok(device) => {
                let mut inner = self.lock();
                inner.generation += 1;
                let generation = inner.generation;
                inner.device = Some((device, generation));
                inner.recovering = false;
                drop(inner);
                tracing::info!(generation, "GPU device ready");
                self.status.send_replace(GpuStatus::Ok(generation));
                true
            }
            Err(e) => {
                tracing::warn!(error = %e, "GPU device creation failed");
                false
            }
        }
    }

    fn fall_back(&self) {
        tracing::warn!(
            "GPU device recovery failed; using the CPU decode path, retrying every 60 s"
        );
        self.status.send_replace(GpuStatus::CpuFallback);
    }
}

#[derive(Clone, Copy)]
enum Recovery {
    /// After a loss: immediate tries, then the 60 s fallback loop.
    Full,
    /// After a failed first creation: only the 60 s fallback loop.
    FallbackOnly,
}

async fn recover(manager: Weak<DeviceManager>, mode: Recovery) {
    if let Recovery::Full = mode {
        for attempt in 0..RECOVERY_TRIES {
            if attempt > 0 {
                tokio::time::sleep(RECOVERY_SPACING).await;
            }
            let Some(m) = manager.upgrade() else { return };
            if m.try_create() {
                return;
            }
        }
        let Some(m) = manager.upgrade() else { return };
        m.fall_back();
    }
    loop {
        tokio::time::sleep(FALLBACK_RETRY).await;
        let Some(m) = manager.upgrade() else { return };
        if m.try_create() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    const REMOVED: i32 = 0x887A_0005_u32 as i32; // DXGI_ERROR_DEVICE_REMOVED

    #[derive(Default)]
    struct FakeDevice {
        removed: Mutex<Option<i32>>,
    }

    impl GpuDevice for FakeDevice {
        fn removed_reason(&self) -> Option<i32> {
            *self.removed.lock().unwrap()
        }
    }

    /// Answers `create` from a script of ok/fail results; panics when it runs out.
    struct FakeFactory {
        script: Mutex<VecDeque<bool>>,
        created: Mutex<Vec<Arc<FakeDevice>>>,
        calls: Mutex<u32>,
    }

    impl FakeFactory {
        fn new(script: &[bool]) -> Arc<Self> {
            Arc::new(Self {
                script: Mutex::new(script.iter().copied().collect()),
                created: Mutex::default(),
                calls: Mutex::default(),
            })
        }
        fn calls(&self) -> u32 {
            *self.calls.lock().unwrap()
        }
        fn device(&self, i: usize) -> Arc<FakeDevice> {
            self.created.lock().unwrap()[i].clone()
        }
    }

    impl DeviceFactory for FakeFactory {
        fn create(&self) -> Result<Arc<dyn GpuDevice>, Error> {
            *self.calls.lock().unwrap() += 1;
            let ok = self
                .script
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected create call");
            if !ok {
                return Err(Error::Internal("fake create failure".into()));
            }
            let d = Arc::new(FakeDevice::default());
            self.created.lock().unwrap().push(d.clone());
            Ok(d)
        }
    }

    /// Lets spawned recovery tasks run up to their next timer.
    async fn settle() {
        for _ in 0..16 {
            tokio::task::yield_now().await;
        }
    }

    async fn advance(d: Duration) {
        tokio::time::advance(d).await;
        settle().await;
    }

    fn status(m: &DeviceManager) -> GpuStatus {
        *m.subscribe().borrow()
    }

    #[tokio::test(start_paused = true)]
    async fn device_manager_recovers_then_falls_back_then_retries() {
        let f = FakeFactory::new(&[true, false, false, false, true]);
        let m = DeviceManager::new(f.clone());
        assert_eq!(status(&m), GpuStatus::Ok(1));
        assert_eq!(m.device().unwrap().1, 1);

        m.report_lost(1);
        assert_eq!(status(&m), GpuStatus::Lost);
        assert!(m.device().is_none());
        m.report_lost(1); // duplicate report: no second recovery
        settle().await;
        assert_eq!(f.calls(), 2); // first try right away
        advance(RECOVERY_SPACING).await;
        assert_eq!(f.calls(), 3);
        assert_eq!(status(&m), GpuStatus::Lost);
        advance(RECOVERY_SPACING).await;
        assert_eq!(f.calls(), 4);
        assert_eq!(status(&m), GpuStatus::CpuFallback);
        assert!(m.device().is_none());

        advance(FALLBACK_RETRY - Duration::from_millis(1)).await;
        assert_eq!(f.calls(), 4);
        advance(Duration::from_millis(1)).await;
        assert_eq!(f.calls(), 5);
        assert_eq!(status(&m), GpuStatus::Ok(2));
        assert_eq!(m.device().unwrap().1, 2);

        m.report_lost(1); // stale generation is ignored
        assert_eq!(status(&m), GpuStatus::Ok(2));
    }

    #[tokio::test(start_paused = true)]
    async fn device_manager_recovers_on_first_try() {
        let f = FakeFactory::new(&[true, true]);
        let m = DeviceManager::new(f.clone());
        let mut rx = m.subscribe();
        m.report_lost(1);
        settle().await;
        assert_eq!(f.calls(), 2);
        assert_eq!(*rx.borrow_and_update(), GpuStatus::Ok(2));
        assert_eq!(m.device().unwrap().1, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn housekeeping_detects_removed_reason() {
        let f = FakeFactory::new(&[true, true]);
        let m = DeviceManager::new(f.clone());
        m.housekeeping();
        assert_eq!(status(&m), GpuStatus::Ok(1)); // healthy device: nothing happens
        assert_eq!(f.calls(), 1);

        *f.device(0).removed.lock().unwrap() = Some(REMOVED);
        let mut rx = m.subscribe();
        m.housekeeping();
        assert!(rx.has_changed().unwrap());
        assert_eq!(*rx.borrow_and_update(), GpuStatus::Lost);
        settle().await;
        assert_eq!(*rx.borrow_and_update(), GpuStatus::Ok(2));
    }

    #[tokio::test(start_paused = true)]
    async fn first_creation_failure_falls_back_and_retries() {
        let f = FakeFactory::new(&[false, true]);
        let m = DeviceManager::new(f.clone());
        assert_eq!(status(&m), GpuStatus::CpuFallback);
        assert!(m.device().is_none());
        m.housekeeping(); // no device: no-op
        settle().await; // the retry task arms its timer
        advance(FALLBACK_RETRY).await;
        assert_eq!(f.calls(), 2);
        assert_eq!(status(&m), GpuStatus::Ok(1));
    }

    #[tokio::test(start_paused = true)]
    async fn recovery_stops_when_manager_is_dropped() {
        let f = FakeFactory::new(&[true, false]);
        let m = DeviceManager::new(f.clone());
        m.report_lost(1);
        settle().await;
        drop(m);
        advance(RECOVERY_SPACING * 3 + FALLBACK_RETRY).await;
        assert_eq!(f.calls(), 2); // no create after the drop (the script would panic)
    }
}
