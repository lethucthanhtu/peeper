//! D3D11 helpers.
//!
//! The real GPU side of the decode path: first non-software DXGI adapter, a D3D11 device
//! with video and BGRA support (multithread protected), the decoder profile probe behind
//! [`D3d11Probe`], and the [`D3d11Factory`] that the `DeviceManager` uses to (re)create the
//! shared device. The FFmpeg hardware device context is not built here; the pipeline builds
//! it from the raw `ID3D11Device` (see [`GpuDevice::d3d11_device`]).
//!
//! With the `fault-injection` feature, `CAMDECK_FAULT=device_lost_after=N` makes the first
//! device created by a [`D3d11Factory`] report `DXGI_ERROR_DEVICE_REMOVED` once the decoder
//! has reported `N` hardware frames through [`fault_tick`]. The recreated device is healthy.
//! Tests can set the threshold directly with [`D3d11Factory::with_fault_after`]. Under the
//! same feature devices are created with the D3D11 debug layer when it is installed, so
//! [`live_object_count`] can see leaked objects.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use camdeck_core::caps::Codec;
use camdeck_core::error::Error;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_NULL;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_DEBUG, D3D11_CREATE_DEVICE_FLAG,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_DECODER_PROFILE_H264_VLD_NOFGT,
    D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, D3D11_SDK_VERSION,
    D3D11_VIDEO_DECODER_DESC, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11VideoDevice,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_NV12, DXGI_FORMAT_P010};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_DEBUG_ALL,
    DXGI_DEBUG_RLO_DETAIL, DXGI_DEBUG_RLO_IGNORE_INTERNAL, DXGI_ERROR_NOT_FOUND,
    DXGI_INFO_QUEUE_MESSAGE, DXGIGetDebugInterface1, IDXGIAdapter, IDXGIAdapter1, IDXGIDebug1,
    IDXGIFactory1, IDXGIInfoQueue,
};
use windows::core::{GUID, Interface};

use crate::device_manager::{DeviceFactory, GpuDevice};
use crate::path::{
    AdapterInfo, DxgiIdentity, GpuAdapter, GpuProbe, Profile, WARP_VENDOR_ID, gpu_adapters,
    resolve_adapter,
};

/// `true` for WARP / the Microsoft Basic Render Driver and anything flagged as a software
/// adapter (`DXGI_ADAPTER_FLAG_SOFTWARE`).
pub fn is_software_adapter(dxgi_flags: u32, vendor_id: u32) -> bool {
    (dxgi_flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0 || vendor_id == WARP_VENDOR_ID
}

fn internal(context: &str, e: &windows::core::Error) -> Error {
    Error::Internal(format!("{context}: {e}"))
}

/// Longest adapter name kept, in characters. Real names are well under this.
const MAX_ADAPTER_NAME: usize = 128;

/// The adapter name from a DXGI description, made safe to show: it comes from the driver,
/// so it is untrusted. Stops at the first NUL, drops control characters (newlines, escapes,
/// bidi controls), trims, and keeps at most [`MAX_ADAPTER_NAME`] characters.
pub(crate) fn clean_adapter_name(raw: &[u16]) -> String {
    let len = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
    String::from_utf16_lossy(&raw[..len])
        .chars()
        .filter(|c| !c.is_control() && !is_bidi_control(*c))
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_ADAPTER_NAME)
        .collect()
}

/// Unicode bidi embedding, override and isolate controls; they can reorder the text around
/// the name. `char::is_control` does not cover them (they are format characters).
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Every hardware (non-software) adapter in DXGI enumeration order, with its stable id.
/// Creates no device.
fn hardware_adapters() -> Result<Vec<(IDXGIAdapter1, GpuAdapter, AdapterInfo)>, Error> {
    // SAFETY: plain factory creation call with no pointer arguments.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }
        .map_err(|e| internal("DXGI factory", &e))?;

    let mut found = Vec::new();
    let mut identities = Vec::new();
    for index in 0u32.. {
        // SAFETY: `factory` is a live COM interface; `index` is a plain value.
        let adapter = match unsafe { factory.EnumAdapters1(index) } {
            Ok(a) => a,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(e) => return Err(internal("DXGI adapter enumeration", &e)),
        };
        // SAFETY: `adapter` is a live COM interface; `GetDesc1` takes no arguments.
        let desc: DXGI_ADAPTER_DESC1 =
            unsafe { adapter.GetDesc1() }.map_err(|e| internal("DXGI adapter description", &e))?;
        if is_software_adapter(desc.Flags, desc.VendorId) {
            continue;
        }
        let name = clean_adapter_name(&desc.Description);
        identities.push(DxgiIdentity {
            vendor_id: desc.VendorId,
            device_id: desc.DeviceId,
            subsys_id: desc.SubSysId,
            revision: desc.Revision,
            name: name.clone(),
        });
        found.push((adapter, name, desc.VendorId));
    }
    Ok(found
        .into_iter()
        .zip(gpu_adapters(&identities))
        .map(|((adapter, name, vendor_id), listed)| {
            let info = AdapterInfo {
                vendor_id,
                software: false,
                name,
            };
            (adapter, listed, info)
        })
        .collect())
}

/// The hardware GPUs a user can pick (WARP and software adapters skipped), in DXGI order.
/// Cheap: it reads adapter descriptions and creates no device. Call it off the UI thread.
pub fn enumerate_adapters() -> Result<Vec<GpuAdapter>, Error> {
    Ok(hardware_adapters()?
        .into_iter()
        .map(|(_, g, _)| g)
        .collect())
}

/// The adapter with id `preferred`, or the first non-software adapter when `preferred` is
/// `None` or not present any more. The flag is `true` when a saved choice was not found.
fn pick_adapter(preferred: Option<&str>) -> Result<(IDXGIAdapter1, AdapterInfo, bool), Error> {
    let mut all = hardware_adapters()?;
    let listed: Vec<GpuAdapter> = all.iter().map(|(_, g, _)| g.clone()).collect();
    let Some((index, missing)) = resolve_adapter(&listed, preferred) else {
        return Err(Error::Internal("no hardware DXGI adapter".into()));
    };
    if missing {
        tracing::warn!(
            wanted = preferred.unwrap_or_default(),
            using = %all[index].2.name,
            "chosen GPU not found; using the default adapter"
        );
    }
    let (adapter, _, info) = all.swap_remove(index);
    Ok((adapter, info, missing))
}

/// `D3D11CreateDevice` on `adapter` with `flags`; returns the device and its immediate context.
fn create_device(
    adapter: &IDXGIAdapter,
    flags: D3D11_CREATE_DEVICE_FLAG,
) -> windows::core::Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    // SAFETY: `adapter` is a live adapter (driver type UNKNOWN requires it) and the out
    // pointers refer to locals that outlive the call.
    unsafe {
        D3D11CreateDevice(
            Some(adapter),
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            flags,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }?;
    match (device, context) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err(windows::core::Error::from(
            windows::Win32::Foundation::E_POINTER,
        )),
    }
}

/// `true` when the D3D11 debug layer (the optional "Graphics Tools" feature) is installed.
/// Checked once with a NULL-driver debug device, the documented probe for the SDK layers.
fn debug_layer_available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        // SAFETY: no adapter, no out pointers; the call only reports success or failure.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_NULL,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_DEBUG,
                None,
                D3D11_SDK_VERSION,
                None,
                None,
                None,
            )
        }
        .is_ok()
    })
}

/// Live D3D11/DXGI objects that the debug layer tracks (devices created with
/// `D3D11_CREATE_DEVICE_DEBUG`, which `fault-injection` builds use when they can). `None`
/// when the debug layer is not installed. Compare two counts; the absolute value includes
/// whatever DXGI keeps alive for the process.
pub fn live_object_count() -> Option<u64> {
    if !debug_layer_available() {
        return None;
    }
    // SAFETY: plain interface queries with no pointer arguments.
    let debug: IDXGIDebug1 = unsafe { DXGIGetDebugInterface1(0) }.ok()?;
    // SAFETY: as above.
    let queue: IDXGIInfoQueue = unsafe { DXGIGetDebugInterface1(0) }.ok()?;
    // SAFETY: `queue` and `debug` are live COM interfaces; the GUID is passed by value.
    unsafe {
        queue.ClearStoredMessages(DXGI_DEBUG_ALL);
        debug
            .ReportLiveObjects(
                DXGI_DEBUG_ALL,
                DXGI_DEBUG_RLO_DETAIL | DXGI_DEBUG_RLO_IGNORE_INTERNAL,
            )
            .ok()?;
    }
    // SAFETY: `queue` is a live COM interface.
    let stored = unsafe { queue.GetNumStoredMessages(DXGI_DEBUG_ALL) };
    let mut live = 0u64;
    for i in 0..stored {
        let mut len = 0usize;
        // SAFETY: a null message pointer asks for the size only; `len` outlives the call.
        if unsafe { queue.GetMessage(DXGI_DEBUG_ALL, i, None, &mut len) }.is_err() || len == 0 {
            continue;
        }
        // u64 storage keeps the buffer aligned for `DXGI_INFO_QUEUE_MESSAGE`.
        let mut buf = vec![0u64; len.div_ceil(8)];
        let msg = buf.as_mut_ptr().cast::<DXGI_INFO_QUEUE_MESSAGE>();
        // SAFETY: `buf` holds at least `len` bytes, suitably aligned, as the call requires.
        if unsafe { queue.GetMessage(DXGI_DEBUG_ALL, i, Some(msg), &mut len) }.is_err() {
            continue;
        }
        // SAFETY: on success the queue filled `msg`; `pDescription` points into `buf` and
        // holds `DescriptionByteLength` bytes (NUL included).
        let text = unsafe {
            let m = &*msg;
            if m.pDescription.is_null() {
                continue;
            }
            std::slice::from_raw_parts(m.pDescription, m.DescriptionByteLength)
        };
        let text = String::from_utf8_lossy(text);
        // One "Live <Interface> at 0x..., Refcount: N" line per object; summaries have no
        // refcount.
        if text.contains("Live ") && text.contains("Refcount") {
            live += 1;
        }
    }
    // SAFETY: `queue` is a live COM interface.
    unsafe { queue.ClearStoredMessages(DXGI_DEBUG_ALL) };
    Some(live)
}

/// The shared D3D11 device on the first hardware adapter.
pub struct D3d11Device {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    adapter: AdapterInfo,
    /// The adapter id that was asked for was not found; this is the default adapter.
    preferred_missing: bool,
    /// Report device removal once `fault_frames() >= n`.
    #[cfg(feature = "fault-injection")]
    fault_after: Option<u64>,
}

// SAFETY: multithread protection is enabled on the device at creation, and D3D11 devices
// are free-threaded; the COM pointers can be used and released from any thread.
unsafe impl Send for D3d11Device {}
// SAFETY: see the `Send` impl above.
unsafe impl Sync for D3d11Device {}

impl fmt::Debug for D3d11Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("D3d11Device")
            .field("adapter", &self.adapter)
            .finish_non_exhaustive()
    }
}

impl D3d11Device {
    /// Creates the device on the adapter with id `preferred` (see [`crate::path::adapter_id`]),
    /// or on the first non-software adapter when `preferred` is `None` or no longer present
    /// ([`GpuDevice::preferred_adapter_missing`] says so). Video and BGRA support,
    /// multithread protected.
    pub fn create(preferred: Option<&str>) -> Result<Arc<Self>, Error> {
        Self::build(preferred).map(Arc::new)
    }

    fn build(preferred: Option<&str>) -> Result<Self, Error> {
        let (adapter, info, preferred_missing) = pick_adapter(preferred)?;
        // `IDXGIAdapter1` derefs to `IDXGIAdapter`.
        let adapter_base: &IDXGIAdapter = &adapter;
        let base = D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        // Under fault injection, prefer the debug layer so `live_object_count` sees leaks;
        // it is an optional Windows feature, so fall back to a plain device without it.
        let created = if cfg!(feature = "fault-injection") && debug_layer_available() {
            create_device(adapter_base, base | D3D11_CREATE_DEVICE_DEBUG)
                .or_else(|_| create_device(adapter_base, base))
        } else {
            create_device(adapter_base, base)
        };
        let (device, context) = created.map_err(|e| internal("D3D11CreateDevice", &e))?;

        let multithread: ID3D10Multithread = device
            .cast()
            .map_err(|e| internal("ID3D10Multithread", &e))?;
        // SAFETY: `multithread` is a live COM interface; the call only flips a device flag.
        // The returned previous state is not needed.
        let _ = unsafe { multithread.SetMultithreadProtected(true) };

        tracing::info!(
            adapter = %info.name,
            vendor_id = info.vendor_id,
            "D3D11 device created"
        );
        Ok(Self {
            device,
            context,
            adapter: info,
            preferred_missing,
            #[cfg(feature = "fault-injection")]
            fault_after: None,
        })
    }

    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    pub fn adapter(&self) -> &AdapterInfo {
        &self.adapter
    }
}

impl GpuDevice for D3d11Device {
    fn removed_reason(&self) -> Option<i32> {
        #[cfg(feature = "fault-injection")]
        if self.fault_after.is_some_and(|n| fault_frames() >= n) {
            return Some(windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED.0);
        }
        // SAFETY: `device` is a live COM interface; the call takes no arguments.
        match unsafe { self.device.GetDeviceRemovedReason() } {
            Ok(()) => None,
            Err(e) => Some(e.code().0),
        }
    }

    fn d3d11_device(&self) -> Option<ID3D11Device> {
        Some(self.device.clone())
    }

    fn preferred_adapter_missing(&self) -> bool {
        self.preferred_missing
    }
}

/// Creates [`D3d11Device`]s. Under `fault-injection` it reads `CAMDECK_FAULT` once in
/// [`D3d11Factory::new`] and applies the threshold to the first device only.
#[derive(Debug)]
pub struct D3d11Factory {
    /// The adapter id to create devices on; `None` is the system default.
    adapter: Option<String>,
    #[cfg(feature = "fault-injection")]
    fault_after: Option<u64>,
    /// `true` until the first device has consumed the threshold.
    #[cfg(feature = "fault-injection")]
    fault_pending: std::sync::atomic::AtomicBool,
}

impl D3d11Factory {
    pub fn new() -> Self {
        Self {
            adapter: None,
            #[cfg(feature = "fault-injection")]
            fault_after: std::env::var("CAMDECK_FAULT")
                .ok()
                .and_then(|spec| parse_fault(&spec)),
            #[cfg(feature = "fault-injection")]
            fault_pending: std::sync::atomic::AtomicBool::new(true),
        }
    }
}

#[cfg(feature = "fault-injection")]
impl D3d11Factory {
    /// Like [`D3d11Factory::new`], but the first device reports loss after `n` frames
    /// regardless of `CAMDECK_FAULT` (tests that cannot set environment variables).
    pub fn with_fault_after(n: u64) -> Self {
        Self {
            adapter: None,
            fault_after: Some(n),
            fault_pending: std::sync::atomic::AtomicBool::new(true),
        }
    }
}

impl D3d11Factory {
    /// Creates devices on the adapter with this id (`None`: the system default). A missing id
    /// falls back to the default adapter at creation time.
    #[must_use]
    pub fn with_adapter(mut self, adapter: Option<String>) -> Self {
        self.adapter = adapter;
        self
    }
}

impl Default for D3d11Factory {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceFactory for D3d11Factory {
    #[cfg(not(feature = "fault-injection"))]
    fn create(&self) -> Result<Arc<dyn GpuDevice>, Error> {
        let device: Arc<dyn GpuDevice> = D3d11Device::create(self.adapter.as_deref())?;
        Ok(device)
    }

    #[cfg(feature = "fault-injection")]
    fn create(&self) -> Result<Arc<dyn GpuDevice>, Error> {
        let take = self.fault_after.is_some()
            && self
                .fault_pending
                .swap(false, std::sync::atomic::Ordering::SeqCst);
        let mut device = match D3d11Device::build(self.adapter.as_deref()) {
            Ok(d) => d,
            Err(e) => {
                if take {
                    // Nothing was created; the next attempt is still the first device.
                    self.fault_pending
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                }
                return Err(e);
            }
        };
        if take {
            device.fault_after = self.fault_after;
            tracing::warn!(after = ?self.fault_after, "fault injection: this device will report loss");
        }
        let device: Arc<dyn GpuDevice> = Arc::new(device);
        Ok(device)
    }
}

/// Parses `device_lost_after=N` (the `CAMDECK_FAULT` value).
#[cfg(feature = "fault-injection")]
fn parse_fault(spec: &str) -> Option<u64> {
    spec.trim()
        .strip_prefix("device_lost_after=")?
        .trim()
        .parse()
        .ok()
}

/// Hardware frames reported by the decoder since start (or the last [`fault_reset`]).
static FAULT_FRAMES: AtomicU64 = AtomicU64::new(0);

/// The decoder calls this once per decoded hardware frame. Counts only under the
/// `fault-injection` feature.
#[cfg(feature = "fault-injection")]
#[inline]
pub fn fault_tick() {
    FAULT_FRAMES.fetch_add(1, Ordering::Relaxed);
}

/// The decoder calls this once per decoded hardware frame. Counts only under the
/// `fault-injection` feature.
#[cfg(not(feature = "fault-injection"))]
#[inline]
pub fn fault_tick() {}

/// Frames counted by [`fault_tick`]; always 0 without the `fault-injection` feature.
pub fn fault_frames() -> u64 {
    FAULT_FRAMES.load(Ordering::Relaxed)
}

/// Resets the frame counter (tests).
#[cfg(feature = "fault-injection")]
pub fn fault_reset() {
    FAULT_FRAMES.store(0, Ordering::Relaxed);
}

/// D3D11 decoder profile GUID and output format that serve this codec and profile.
/// H.264 `Other` (Baseline, Main) uses the same VLD decoder as High.
fn decoder_profile(codec: Codec, profile: Profile) -> Option<(GUID, DXGI_FORMAT)> {
    match (codec, profile) {
        (Codec::H264, Profile::H264High | Profile::Other) => {
            Some((D3D11_DECODER_PROFILE_H264_VLD_NOFGT, DXGI_FORMAT_NV12))
        }
        (Codec::H265, Profile::HevcMain) => {
            Some((D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, DXGI_FORMAT_NV12))
        }
        (Codec::H265, Profile::HevcMain10) => {
            Some((D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, DXGI_FORMAT_P010))
        }
        _ => None,
    }
}

/// The real [`GpuProbe`]: asks the D3D11 video device what it can decode.
#[derive(Clone, Debug)]
pub struct D3d11Probe {
    device: Option<Arc<D3d11Device>>,
}

impl D3d11Probe {
    /// `None` means the device could not be created: no adapter, nothing supported.
    pub fn new(device: Option<Arc<D3d11Device>>) -> Self {
        Self { device }
    }
}

impl GpuProbe for D3d11Probe {
    fn adapter(&self) -> Result<AdapterInfo, Error> {
        match &self.device {
            Some(d) => Ok(d.adapter().clone()),
            None => Err(Error::Internal("no D3D11 device".into())),
        }
    }

    fn supports(&self, codec: Codec, profile: Profile, w: u32, h: u32) -> bool {
        let Some(dev) = &self.device else {
            return false;
        };
        let Some((guid, format)) = decoder_profile(codec, profile) else {
            return false;
        };
        let Ok(video) = dev.device().cast::<ID3D11VideoDevice>() else {
            return false;
        };
        // SAFETY: `video` is a live COM interface; `&guid` points to a valid GUID for the
        // duration of the call.
        let format_ok = unsafe { video.CheckVideoDecoderFormat(&guid, format) }
            .is_ok_and(|supported| supported.as_bool());
        if !format_ok {
            return false;
        }
        let desc = D3D11_VIDEO_DECODER_DESC {
            Guid: guid,
            SampleWidth: w,
            SampleHeight: h,
            OutputFormat: format,
        };
        // SAFETY: `video` is a live COM interface; `&desc` points to a valid descriptor for
        // the duration of the call.
        unsafe { video.GetVideoDecoderConfigCount(&desc) }.is_ok_and(|count| count > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapter_name_is_cleaned() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let mut raw = wide("NVIDIA GeForce RTX 3060");
        raw.extend([0, b'x' as u16]);
        assert_eq!(clean_adapter_name(&raw), "NVIDIA GeForce RTX 3060");
        assert_eq!(
            clean_adapter_name(&wide(" Evil\nGPU\u{1b}[31m\u{202E}gpu\t ")),
            "EvilGPU[31mgpu"
        );
        let long = wide(&"A".repeat(300));
        assert_eq!(clean_adapter_name(&long).chars().count(), MAX_ADAPTER_NAME);
        assert_eq!(clean_adapter_name(&[0; 4]), "");
    }

    #[test]
    fn software_adapter_detection() {
        let soft = DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32;
        assert!(is_software_adapter(soft, 0x10DE));
        assert!(is_software_adapter(0, 0x1414));
        assert!(!is_software_adapter(0, 0x10DE));
    }

    #[test]
    fn decoder_profile_mapping() {
        let nv12 = DXGI_FORMAT_NV12;
        let h264 = Some((D3D11_DECODER_PROFILE_H264_VLD_NOFGT, nv12));
        assert_eq!(decoder_profile(Codec::H264, Profile::H264High), h264);
        assert_eq!(decoder_profile(Codec::H264, Profile::Other), h264);
        assert_eq!(
            decoder_profile(Codec::H265, Profile::HevcMain),
            Some((D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, nv12))
        );
        assert_eq!(
            decoder_profile(Codec::H265, Profile::HevcMain10),
            Some((D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, DXGI_FORMAT_P010))
        );
        assert_eq!(decoder_profile(Codec::H264, Profile::HevcMain), None);
        assert_eq!(decoder_profile(Codec::H264, Profile::HevcMain10), None);
        assert_eq!(decoder_profile(Codec::H265, Profile::H264High), None);
        assert_eq!(decoder_profile(Codec::H265, Profile::Other), None);
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    fn parse_fault_specs() {
        assert_eq!(parse_fault("device_lost_after=30"), Some(30));
        assert_eq!(parse_fault(" device_lost_after=0 "), Some(0));
        assert_eq!(parse_fault(""), None);
        assert_eq!(parse_fault("foo"), None);
        assert_eq!(parse_fault("device_lost_after="), None);
        assert_eq!(parse_fault("device_lost_after=x"), None);
        assert_eq!(parse_fault("device_lost_after=-1"), None);
    }

    #[test]
    fn probe_without_device_supports_nothing() {
        let probe = D3d11Probe::new(None);
        assert!(matches!(probe.adapter(), Err(Error::Internal(_))));
        for (codec, profile) in [
            (Codec::H264, Profile::H264High),
            (Codec::H264, Profile::Other),
            (Codec::H265, Profile::HevcMain),
            (Codec::H265, Profile::HevcMain10),
        ] {
            assert!(!probe.supports(codec, profile, 1920, 1080));
        }
    }

    #[test]
    #[ignore = "needs a real GPU"]
    fn real_gpu_smoke() {
        let device = D3d11Device::create(None).expect("device");
        assert!(!device.adapter().is_software());
        assert!(!device.adapter().name.is_empty());
        assert!(device.removed_reason().is_none());
        assert!(device.d3d11_device().is_some());
        let probe = D3d11Probe::new(Some(device));
        assert!(probe.adapter().is_ok());
        // Capability depends on the GPU; just make sure the probe runs.
        let h264 = probe.supports(Codec::H264, Profile::H264High, 1920, 1080);
        println!("H.264 High 1080p hardware decode: {h264}");
    }
}
