//! D3D11 device selection, adapter info, decoder profile probe and the FFmpeg D3D11VA device context.

use anyhow::Result;
use core::ffi::c_void;
use ffmpeg_sys_next as ffi;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
    D3D11_DECODER_PROFILE_H264_VLD_NOFGT, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN,
    D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, D3D11_SDK_VERSION, D3D11_VIDEO_DECODER_DESC,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11VideoDevice,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_FORMAT_P010};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND,
    IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1,
};
use windows::core::Interface;

/// `true` for WARP / the Microsoft Basic Render Driver and anything flagged as a software adapter.
pub fn is_software_adapter(dxgi_flags: u32, vendor_id: u32) -> bool {
    (dxgi_flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32)) != 0 || vendor_id == 0x1414
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdapterInfo {
    pub description: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub driver_version: String,
    pub dedicated_video_memory_mb: u64,
    pub is_software: bool,
}

pub struct GpuDevice {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub adapter: AdapterInfo,
    hw_device_ref: *mut ffi::AVBufferRef,
}

unsafe impl Send for GpuDevice {}
unsafe impl Sync for GpuDevice {}

impl Drop for GpuDevice {
    fn drop(&mut self) {
        if !self.hw_device_ref.is_null() {
            unsafe {
                ffi::av_buffer_unref(&mut self.hw_device_ref);
            }
        }
    }
}

impl GpuDevice {
    pub fn hw_device_ref(&self) -> *mut ffi::AVBufferRef {
        self.hw_device_ref
    }
}

/// Build driver version string from UMD version (four 16-bit words: a.b.c.d)
fn build_driver_version(umd_version: i64) -> String {
    let a = ((umd_version >> 48) & 0xFFFF) as u16;
    let b = ((umd_version >> 32) & 0xFFFF) as u16;
    let c = ((umd_version >> 16) & 0xFFFF) as u16;
    let d = (umd_version & 0xFFFF) as u16;
    format!("{a}.{b}.{c}.{d}")
}

pub fn create_device() -> Result<Arc<GpuDevice>> {
    // Step 1: Enumerate DXGI adapters and pick first non-software adapter
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };

    let mut adapter_info_opt: Option<AdapterInfo> = None;
    let mut adapter_opt: Option<IDXGIAdapter1> = None;

    for i in 0.. {
        let adapter_result: windows::core::Result<IDXGIAdapter1> =
            unsafe { factory.EnumAdapters1(i) };
        let adapter = match adapter_result {
            Ok(a) => a,
            Err(e) => {
                if e.code() == DXGI_ERROR_NOT_FOUND {
                    break;
                }
                return Err(e.into());
            }
        };

        let desc: DXGI_ADAPTER_DESC1 = unsafe { adapter.GetDesc1()? };

        let flags = desc.Flags;
        let vendor_id = desc.VendorId;

        if is_software_adapter(flags, vendor_id) {
            continue;
        }

        // Get driver version via CheckInterfaceSupport
        let driver_version = unsafe {
            let iid = IDXGIDevice::IID;
            let version = adapter.CheckInterfaceSupport(&iid)?;
            build_driver_version(version)
        };

        // Convert description from wide string
        let description = String::from_utf16_lossy(&desc.Description)
            .trim_end_matches('\0')
            .to_string();

        adapter_info_opt = Some(AdapterInfo {
            description,
            vendor_id,
            device_id: desc.DeviceId,
            driver_version,
            dedicated_video_memory_mb: (desc.DedicatedVideoMemory / (1024 * 1024)) as u64,
            is_software: false,
        });
        adapter_opt = Some(adapter);
        break;
    }

    let adapter = adapter_opt.ok_or_else(|| anyhow::anyhow!("no hardware DXGI adapter found"))?;
    let adapter_info = adapter_info_opt.unwrap();

    // Step 2: Create D3D11 device on the selected adapter
    // IDXGIAdapter1 derefs to IDXGIAdapter
    let adapter_base: &IDXGIAdapter = &adapter;
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;

    unsafe {
        D3D11CreateDevice(
            Some(adapter_base),
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }

    let device = device.ok_or_else(|| anyhow::anyhow!("D3D11CreateDevice returned null device"))?;
    let context =
        context.ok_or_else(|| anyhow::anyhow!("D3D11CreateDevice returned null context"))?;

    // Step 3: Enable multithread protection via ID3D10Multithread
    let multithread: ID3D10Multithread = device.cast()?;
    unsafe {
        let _ = multithread.SetMultithreadProtected(true);
    }

    // Step 4: Create FFmpeg D3D11VA device context
    let hw_device_ref = unsafe {
        let mut buf = ffi::av_hwdevice_ctx_alloc(ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA);
        if buf.is_null() {
            return Err(anyhow::anyhow!("av_hwdevice_ctx_alloc failed"));
        }

        // Cast hwctx to AVD3D11VADeviceContext and set device
        // AVBufferRef.data points to AVHWDeviceContext, whose hwctx points to AVD3D11VADeviceContext
        let hwdevice_ctx = (*buf).data as *mut ffi::AVHWDeviceContext;
        if hwdevice_ctx.is_null() {
            ffi::av_buffer_unref(&mut buf);
            return Err(anyhow::anyhow!("AVHWDeviceContext not available"));
        }

        let hwctx = (*hwdevice_ctx).hwctx as *mut ffi::AVD3D11VADeviceContext;
        if hwctx.is_null() {
            ffi::av_buffer_unref(&mut buf);
            return Err(anyhow::anyhow!(
                "AVD3D11VADeviceContext not available in hwctx"
            ));
        }

        // AddRef the device for FFmpeg (into_raw consumes the owned interface, AddRefs and forgets)
        let device_raw: *mut c_void = device.clone().into_raw();
        (*hwctx).device = device_raw as *mut _;

        // Initialize the hw device context
        let ret = ffi::av_hwdevice_ctx_init(buf);
        if ret < 0 {
            ffi::av_buffer_unref(&mut buf);
            return Err(anyhow::anyhow!("av_hwdevice_ctx_init failed: {}", ret));
        }

        buf
    };

    Ok(Arc::new(GpuDevice {
        device,
        context,
        adapter: adapter_info,
        hw_device_ref,
    }))
}

pub fn probe_profiles(dev: &GpuDevice, width: u32, height: u32) -> Vec<(String, bool)> {
    let video_device_result: windows::core::Result<ID3D11VideoDevice> = dev.device.cast();
    let video_device = match video_device_result {
        Ok(v) => v,
        Err(_) => {
            return vec![
                ("h264_vld_nofgt".to_string(), false),
                ("hevc_vld_main".to_string(), false),
                ("hevc_vld_main10".to_string(), false),
            ];
        }
    };

    let profiles = [
        (
            "h264_vld_nofgt",
            &D3D11_DECODER_PROFILE_H264_VLD_NOFGT,
            DXGI_FORMAT_NV12,
        ),
        (
            "hevc_vld_main",
            &D3D11_DECODER_PROFILE_HEVC_VLD_MAIN,
            DXGI_FORMAT_NV12,
        ),
        (
            "hevc_vld_main10",
            &D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10,
            DXGI_FORMAT_P010,
        ),
    ];

    profiles
        .iter()
        .map(|(name, guid, format)| {
            let format_supported = unsafe {
                video_device
                    .CheckVideoDecoderFormat(*guid as *const _, *format)
                    .map(|b| b.as_bool())
                    .unwrap_or(false)
            };

            let config_count = if format_supported {
                let desc = D3D11_VIDEO_DECODER_DESC {
                    Guid: **guid,
                    SampleWidth: width,
                    SampleHeight: height,
                    OutputFormat: *format,
                };
                unsafe {
                    video_device
                        .GetVideoDecoderConfigCount(&desc)
                        .map(|c| c > 0)
                        .unwrap_or(false)
                }
            } else {
                false
            };

            (name.to_string(), format_supported && config_count)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE;

    #[test]
    fn software_adapter_detection() {
        assert!(is_software_adapter(
            DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32,
            0x10DE
        ));
        assert!(is_software_adapter(0, 0x1414));
        assert!(!is_software_adapter(0, 0x10DE));
    }
}
