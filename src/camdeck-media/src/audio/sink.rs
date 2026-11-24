//! Audio output: the [`AudioSink`] trait, the WASAPI shared-mode sink and a fake for tests.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Where decoded audio goes. Created and used on the player thread only.
pub trait AudioSink {
    /// The output mix format: (sample rate, channels). Samples are interleaved `f32`.
    fn format(&self) -> (u32, u16);
    /// Writes as many whole frames of `samples` as the output takes now, without blocking;
    /// returns the number of frames written.
    fn write(&mut self, samples: &[f32]) -> Result<usize, String>;
    /// Audio already queued in the output, not yet heard.
    fn latency(&self) -> Duration;
}

/// Makes the sink of a player; called on the player thread when the first packet arrives.
pub type SinkFactory = Arc<dyn Fn() -> Result<Box<dyn AudioSink>, String> + Send + Sync>;

/// The default Windows output device in shared mode.
pub fn wasapi_factory() -> SinkFactory {
    Arc::new(|| WasapiSink::open().map(|s| Box::new(s) as Box<dyn AudioSink>))
}

/// A sink that records everything written to it.
pub struct FakeSink {
    rate: u32,
    channels: u16,
    written: Arc<Mutex<Vec<f32>>>,
}

impl FakeSink {
    /// A factory of fake sinks with the given format, the count of sinks it made and the
    /// samples they received.
    pub fn factory(
        rate: u32,
        channels: u16,
    ) -> (SinkFactory, Arc<AtomicUsize>, Arc<Mutex<Vec<f32>>>) {
        let made = Arc::new(AtomicUsize::new(0));
        let written = Arc::new(Mutex::new(Vec::new()));
        let (m, w) = (Arc::clone(&made), Arc::clone(&written));
        let factory: SinkFactory = Arc::new(move || {
            m.fetch_add(1, Relaxed);
            Ok(Box::new(FakeSink {
                rate,
                channels,
                written: Arc::clone(&w),
            }) as Box<dyn AudioSink>)
        });
        (factory, made, written)
    }
}

impl AudioSink for FakeSink {
    fn format(&self) -> (u32, u16) {
        (self.rate, self.channels)
    }

    fn write(&mut self, samples: &[f32]) -> Result<usize, String> {
        let ch = usize::from(self.channels.max(1));
        let frames = samples.len() / ch;
        self.written
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .extend_from_slice(&samples[..frames * ch]);
        Ok(frames)
    }

    fn latency(&self) -> Duration {
        Duration::ZERO
    }
}

pub use wasapi::WasapiSink;

mod wasapi {
    use std::time::Duration;

    use windows::Win32::Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient,
        IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };

    use super::AudioSink;

    /// `WAVE_FORMAT_IEEE_FLOAT`.
    const IEEE_FLOAT: u16 = 3;
    /// Shared-mode buffer: 200 ms in 100 ns units.
    const BUFFER_HNS: i64 = 2_000_000;

    struct Client {
        client: IAudioClient,
        render: IAudioRenderClient,
    }

    /// A WASAPI shared-mode render client on the default console output, fed `f32` at the
    /// mix rate and channel count (Windows converts to the device format). Polled, no event.
    pub struct WasapiSink {
        inner: Option<Client>,
        rate: u32,
        channels: u16,
        buffer_frames: u32,
        com: bool,
    }

    fn e(what: &str, err: windows::core::Error) -> String {
        format!("{what}: {err}")
    }

    impl WasapiSink {
        pub fn open() -> Result<WasapiSink, String> {
            // SAFETY: COM initialisation of the calling (player) thread; balanced in Drop
            // only when it succeeded. RPC_E_CHANGED_MODE leaves COM usable in the other mode.
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let mut me = WasapiSink {
                inner: None,
                rate: 0,
                channels: 0,
                buffer_frames: 0,
                com,
            };
            // SAFETY: plain COM calls on interfaces owned by this function; the mix format
            // pointer is read once and freed with CoTaskMemFree as documented.
            unsafe {
                let devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                        .map_err(|x| e("device enumerator", x))?;
                let device = devices
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .map_err(|x| e("no default output device", x))?;
                let client: IAudioClient = device
                    .Activate(CLSCTX_ALL, None)
                    .map_err(|x| e("audio client", x))?;
                let mix = client.GetMixFormat().map_err(|x| e("mix format", x))?;
                if mix.is_null() {
                    return Err("mix format: null".into());
                }
                let rate = std::ptr::addr_of!((*mix).nSamplesPerSec).read_unaligned();
                let channels = std::ptr::addr_of!((*mix).nChannels).read_unaligned();
                CoTaskMemFree(Some(mix as *const _));
                if rate == 0 || channels == 0 {
                    return Err("mix format: empty".into());
                }
                let fmt = WAVEFORMATEX {
                    wFormatTag: IEEE_FLOAT,
                    nChannels: channels,
                    nSamplesPerSec: rate,
                    nAvgBytesPerSec: rate * u32::from(channels) * 4,
                    nBlockAlign: channels * 4,
                    wBitsPerSample: 32,
                    cbSize: 0,
                };
                client
                    .Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                        BUFFER_HNS,
                        0,
                        &fmt,
                        None,
                    )
                    .map_err(|x| e("audio client init", x))?;
                let buffer_frames = client.GetBufferSize().map_err(|x| e("buffer size", x))?;
                let render: IAudioRenderClient =
                    client.GetService().map_err(|x| e("render client", x))?;
                client.Start().map_err(|x| e("audio start", x))?;
                me.inner = Some(Client { client, render });
                me.rate = rate;
                me.channels = channels;
                me.buffer_frames = buffer_frames;
            }
            Ok(me)
        }

        fn padding(&self) -> Result<u32, String> {
            let Some(c) = &self.inner else {
                return Err("audio client closed".into());
            };
            // SAFETY: plain COM call on an owned interface.
            unsafe { c.client.GetCurrentPadding() }.map_err(|x| e("padding", x))
        }
    }

    impl AudioSink for WasapiSink {
        fn format(&self) -> (u32, u16) {
            (self.rate, self.channels)
        }

        fn write(&mut self, samples: &[f32]) -> Result<usize, String> {
            let ch = usize::from(self.channels.max(1));
            let free = self.buffer_frames.saturating_sub(self.padding()?) as usize;
            let n = free.min(samples.len() / ch);
            if n == 0 {
                return Ok(0);
            }
            let Some(c) = &self.inner else {
                return Err("audio client closed".into());
            };
            // SAFETY: GetBuffer returns room for `n` frames of the initialised format
            // (`ch` f32 samples each), valid until ReleaseBuffer.
            unsafe {
                let buf = c
                    .render
                    .GetBuffer(n as u32)
                    .map_err(|x| e("get buffer", x))?;
                std::ptr::copy_nonoverlapping(samples.as_ptr(), buf.cast::<f32>(), n * ch);
                c.render
                    .ReleaseBuffer(n as u32, 0)
                    .map_err(|x| e("release buffer", x))?;
            }
            Ok(n)
        }

        fn latency(&self) -> Duration {
            match self.padding() {
                Ok(p) if self.rate > 0 => {
                    Duration::from_micros(u64::from(p) * 1_000_000 / u64::from(self.rate))
                }
                _ => Duration::ZERO,
            }
        }
    }

    impl Drop for WasapiSink {
        fn drop(&mut self) {
            if let Some(c) = self.inner.take() {
                // SAFETY: plain COM call on an owned interface.
                let _ = unsafe { c.client.Stop() };
                drop(c);
            }
            if self.com {
                // SAFETY: balances the successful CoInitializeEx of this thread, after every
                // interface of this sink was released.
                unsafe { CoUninitialize() };
            }
        }
    }
}
