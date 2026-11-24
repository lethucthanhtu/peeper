//! Microphone capture for talk: 8 kHz mono `f32` chunks.
//!
//! The WASAPI client opens the default communications capture device in shared mode at the
//! mix rate (Windows converts to `f32`), polls it every 10 ms on its own thread, mixes to
//! mono and resamples to 8 kHz with the linear [`Resampler`]. Linear interpolation has no
//! anti-aliasing filter; speech energy above 4 kHz folds back a little, which is accepted
//! next to G.711's own band limit. There is no echo cancellation (ADR-0017).

use std::fmt;

use tokio::sync::mpsc;

/// Talk sample rate.
pub const RATE: u32 = 8000;

/// Why the microphone could not be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MicError {
    /// No capture device is plugged in or enabled.
    Missing,
    /// Windows privacy settings block microphone access for desktop apps.
    Denied,
    Failed(String),
}

impl fmt::Display for MicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MicError::Missing => f.write_str("no microphone"),
            MicError::Denied => f.write_str("microphone access denied"),
            MicError::Failed(why) => write!(f, "microphone failed: {why}"),
        }
    }
}

/// An open microphone. Chunks of 8 kHz mono samples arrive on `rx`; dropping the value
/// stops the capture.
pub struct MicStream {
    pub rx: mpsc::Receiver<Vec<f32>>,
    _stop: Box<dyn Send>,
}

impl MicStream {
    /// Wraps a receiver; `stop` is dropped together with the stream.
    pub fn new(rx: mpsc::Receiver<Vec<f32>>, stop: impl Send + 'static) -> MicStream {
        MicStream {
            rx,
            _stop: Box::new(stop),
        }
    }
}

/// Opens a microphone. Blocking: call it from `spawn_blocking`.
pub trait Microphone: Send + Sync + 'static {
    fn open(&self) -> Result<MicStream, MicError>;
}

/// The default Windows capture device.
#[derive(Clone, Copy, Debug, Default)]
pub struct WasapiMic;

impl Microphone for WasapiMic {
    fn open(&self) -> Result<MicStream, MicError> {
        wasapi::open()
    }
}

/// Chunks buffered between the capture thread and the sender: about 640 ms.
const QUEUE: usize = 64;

mod wasapi {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use tokio::sync::mpsc;
    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient,
        IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eCapture, eCommunications,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };
    use windows::core::HRESULT;

    use super::{MicError, MicStream, QUEUE, RATE};
    use crate::audio::resample::{Resampler, map_channels};

    const IEEE_FLOAT: u16 = 3;
    const BUFFER_HNS: i64 = 2_000_000;
    const E_ACCESSDENIED: HRESULT = HRESULT(0x8007_0005_u32 as i32);
    const E_NOTFOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);

    fn e(what: &str, err: windows::core::Error) -> MicError {
        match err.code() {
            E_ACCESSDENIED => MicError::Denied,
            _ => MicError::Failed(format!("{what}: {err}")),
        }
    }

    struct Stop(Arc<AtomicBool>);

    impl Drop for Stop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    pub fn open() -> Result<MicStream, MicError> {
        let (tx, rx) = mpsc::channel(QUEUE);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::Builder::new()
            .name("camdeck-mic".into())
            .spawn(move || {
                // SAFETY: COM initialisation of this capture thread, balanced at the end of
                // the closure only when it succeeded.
                let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                match Capture::open() {
                    Ok(c) => {
                        let _ = ready_tx.send(Ok(()));
                        c.run(&tx, &flag);
                    }
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                    }
                }
                if com {
                    // SAFETY: every interface of the capture was dropped above.
                    unsafe { CoUninitialize() };
                }
            })
            .map_err(|x| MicError::Failed(format!("capture thread: {x}")))?;
        ready_rx
            .recv()
            .map_err(|_| MicError::Failed("capture thread ended".into()))??;
        Ok(MicStream::new(rx, Stop(stop)))
    }

    struct Capture {
        client: IAudioClient,
        capture: IAudioCaptureClient,
        rate: u32,
        channels: u16,
    }

    impl Capture {
        fn open() -> Result<Capture, MicError> {
            // SAFETY: plain COM calls on interfaces owned by this function; the mix format
            // pointer is read once and freed with CoTaskMemFree as documented.
            unsafe {
                let devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                        .map_err(|x| e("device enumerator", x))?;
                let device = devices
                    .GetDefaultAudioEndpoint(eCapture, eCommunications)
                    .map_err(|x| match x.code() {
                        E_NOTFOUND => MicError::Missing,
                        _ => e("default microphone", x),
                    })?;
                let client: IAudioClient = device
                    .Activate(CLSCTX_ALL, None)
                    .map_err(|x| e("audio client", x))?;
                let mix = client.GetMixFormat().map_err(|x| e("mix format", x))?;
                if mix.is_null() {
                    return Err(MicError::Failed("mix format: null".into()));
                }
                let rate = std::ptr::addr_of!((*mix).nSamplesPerSec).read_unaligned();
                let channels = std::ptr::addr_of!((*mix).nChannels).read_unaligned();
                CoTaskMemFree(Some(mix as *const _));
                if rate == 0 || channels == 0 {
                    return Err(MicError::Failed("mix format: empty".into()));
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
                let capture: IAudioCaptureClient =
                    client.GetService().map_err(|x| e("capture client", x))?;
                client.Start().map_err(|x| e("audio start", x))?;
                Ok(Capture {
                    client,
                    capture,
                    rate,
                    channels,
                })
            }
        }

        /// Polls until `stop` or the receiver goes away.
        fn run(self, tx: &mpsc::Sender<Vec<f32>>, stop: &AtomicBool) {
            let ch = usize::from(self.channels);
            let mut mono = Resampler::new(1);
            let mut raw = Vec::new();
            while !stop.load(Ordering::Relaxed) && !tx.is_closed() {
                std::thread::sleep(Duration::from_millis(10));
                raw.clear();
                if let Err(err) = self.drain(&mut raw, ch) {
                    tracing::debug!(error = %err, "microphone capture ended");
                    break;
                }
                if raw.is_empty() {
                    continue;
                }
                let m = map_channels(&raw, self.channels, 1);
                let mut out = Vec::with_capacity(m.len() * RATE as usize / self.rate as usize + 2);
                mono.process(&m, self.rate, RATE, &mut out);
                if !out.is_empty() {
                    // A full queue means the sender is stuck; dropping keeps latency bounded.
                    let _ = tx.try_send(out);
                }
            }
            // SAFETY: plain COM call on an owned interface.
            let _ = unsafe { self.client.Stop() };
        }

        /// Appends every captured packet to `raw`.
        fn drain(&self, raw: &mut Vec<f32>, ch: usize) -> windows::core::Result<()> {
            // SAFETY: GetBuffer hands out `frames` frames of the initialised format (`ch`
            // f32 samples each), valid until the matching ReleaseBuffer.
            unsafe {
                while self.capture.GetNextPacketSize()? > 0 {
                    let mut data = std::ptr::null_mut();
                    let mut frames = 0u32;
                    let mut flags = 0u32;
                    self.capture
                        .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                    let n = frames as usize * ch;
                    if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                        raw.extend(std::iter::repeat_n(0.0, n));
                    } else {
                        raw.extend_from_slice(std::slice::from_raw_parts(data.cast::<f32>(), n));
                    }
                    self.capture.ReleaseBuffer(frames)?;
                }
            }
            Ok(())
        }
    }
}
