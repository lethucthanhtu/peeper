//! D3D11VA decode on the shared device.
//!
//! Ported from spike S1 (`decode/hw.rs`): FFmpeg D3D11VA decode with an `hw_device_ctx`
//! built from the `DeviceManager`'s `ID3D11Device`, then `VideoProcessorBlt` to a
//! tile-sized BGRA texture, then a staging copy, `Map` and a row copy into the pooled
//! buffer. This decoder never falls back by itself; the pipeline switches to the CPU path
//! when opening or the first frame fails.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr;

use camdeck_core::caps::Codec;
use camdeck_core::error::Error;
use camdeck_core::frame::TileSize;
use ffmpeg_sys_next as ff;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_DECODER_PROFILE_H264_VLD_NOFGT,
    D3D11_DECODER_PROFILE_HEVC_VLD_MAIN, D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIDEO_DECODER_DESC,
    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_COLOR_SPACE,
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    ID3D11VideoContext, ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorInputView, ID3D11VideoProcessorOutputView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_FORMAT_P010, DXGI_RATIONAL,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter1, IDXGIDevice};
use windows::core::{GUID, Interface};

use super::decode_cpu::{Decoder, MAX_CONSECUTIVE_ERRORS, Recv, err_str};
use super::{AccessUnit, CropPx, Output, Scale, TileDecoder};
use crate::d3d::is_software_adapter;
use crate::path::{AdapterInfo, DecodePath, GpuProbe, Profile};

/// Access units sent without any decoded frame after which opening counts as failed.
pub const MAX_AUS_WITHOUT_FRAME: u32 = 30;
/// Extra surfaces in FFmpeg's pool: the snapshot reference plus slack (spec: `+ 1`).
const EXTRA_HW_FRAMES: i32 = 3;
/// Safety bound on cached input views; FFmpeg's surface pool is far smaller.
const INPUT_VIEW_CACHE_MAX: usize = 64;
/// D3D11_VIDEO_PROCESSOR_COLOR_SPACE bits: YCbCr_Matrix (bit 2) = BT.709,
/// Nominal_Range (bits 4-5) = 1 (16-235 studio range).
const STREAM_BT709_STUDIO: u32 = 1 << 2 | 1 << 4;
/// Usage = playback, RGB_Range (bit 1) = 0 (full 0-255).
const OUTPUT_RGB_FULL: u32 = 0;

fn win(context: &str, e: &windows::core::Error) -> String {
    format!("{context}: {e}")
}

/// D3D11 decoder profile GUID and output format for a codec profile (same table as
/// `d3d::D3d11Probe`, whose helper is private to that module).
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

/// [`GpuProbe`] over the `DeviceManager`'s current device; `None` means no device.
pub(crate) struct DeviceProbe(pub Option<ID3D11Device>);

impl GpuProbe for DeviceProbe {
    fn adapter(&self) -> Result<AdapterInfo, Error> {
        let dev = self
            .0
            .as_ref()
            .ok_or_else(|| Error::Internal("no D3D11 device".into()))?;
        let map = |c: &str, e: windows::core::Error| Error::Internal(win(c, &e));
        let dxgi: IDXGIDevice = dev.cast().map_err(|e| map("IDXGIDevice", e))?;
        // SAFETY: live COM interfaces; the calls take no pointer arguments.
        let desc = unsafe {
            let adapter: IDXGIAdapter1 = dxgi
                .GetAdapter()
                .map_err(|e| map("GetAdapter", e))?
                .cast()
                .map_err(|e| map("IDXGIAdapter1", e))?;
            adapter.GetDesc1().map_err(|e| map("GetDesc1", e))?
        };
        let len = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        Ok(AdapterInfo {
            vendor_id: desc.VendorId,
            software: is_software_adapter(desc.Flags, desc.VendorId),
            name: String::from_utf16_lossy(&desc.Description[..len]),
        })
    }

    fn supports(&self, codec: Codec, profile: Profile, w: u32, h: u32) -> bool {
        let (Some(dev), Some((guid, format))) = (self.0.as_ref(), decoder_profile(codec, profile))
        else {
            return false;
        };
        let Ok(vdev) = dev.cast::<ID3D11VideoDevice>() else {
            return false;
        };
        // Unknown size: probe a common one; the open + first-frame check catches the rest.
        let (w, h) = if w == 0 || h == 0 {
            (1920, 1080)
        } else {
            (w, h)
        };
        // SAFETY: live interface; the GUID and descriptor outlive the calls.
        unsafe {
            if !vdev
                .CheckVideoDecoderFormat(&guid, format)
                .is_ok_and(|b| b.as_bool())
            {
                return false;
            }
            let desc = D3D11_VIDEO_DECODER_DESC {
                Guid: guid,
                SampleWidth: w,
                SampleHeight: h,
                OutputFormat: format,
            };
            vdev.GetVideoDecoderConfigCount(&desc).is_ok_and(|n| n > 0)
        }
    }
}

/// Copies `rows` rows of `row_bytes` from a pitched source into a packed destination.
///
/// # Safety
/// `src` must be readable for `(rows - 1) * pitch + row_bytes` bytes.
pub(crate) unsafe fn copy_rows(
    src: *const u8,
    pitch: usize,
    dst: &mut [u8],
    row_bytes: usize,
    rows: usize,
) {
    assert!(pitch >= row_bytes && dst.len() >= row_bytes * rows);
    for y in 0..rows {
        // SAFETY: caller guarantees the source extent; dst was length-checked above.
        unsafe {
            ptr::copy_nonoverlapping(
                src.add(y * pitch),
                dst.as_mut_ptr().add(y * row_bytes),
                row_bytes,
            )
        };
    }
}

unsafe extern "C" fn get_format(
    _: *mut ff::AVCodecContext,
    mut fmt: *const ff::AVPixelFormat,
) -> ff::AVPixelFormat {
    // SAFETY: FFmpeg passes a list terminated by AV_PIX_FMT_NONE.
    unsafe {
        while *fmt != ff::AVPixelFormat::AV_PIX_FMT_NONE {
            if *fmt == ff::AVPixelFormat::AV_PIX_FMT_D3D11 {
                return *fmt;
            }
            fmt = fmt.add(1);
        }
    }
    ff::AVPixelFormat::AV_PIX_FMT_NONE
}

/// A new `AV_HWDEVICE_TYPE_D3D11VA` device context around `device` (FFmpeg takes its own
/// reference to the device and releases it with the context).
///
/// # Safety
/// `device` must be a live D3D11 device with video support.
unsafe fn hw_device_ctx(device: &ID3D11Device) -> Result<*mut ff::AVBufferRef, String> {
    // SAFETY: standard FFmpeg hwdevice setup; the buffer is freed on every error path.
    unsafe {
        let mut buf = ff::av_hwdevice_ctx_alloc(ff::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA);
        if buf.is_null() {
            return Err("av_hwdevice_ctx_alloc(D3D11VA) failed".into());
        }
        let hwdev = (*buf).data as *mut ff::AVHWDeviceContext;
        let hwctx = if hwdev.is_null() {
            ptr::null_mut()
        } else {
            (*hwdev).hwctx as *mut ff::AVD3D11VADeviceContext
        };
        if hwctx.is_null() {
            ff::av_buffer_unref(&mut buf);
            return Err("AVD3D11VADeviceContext not available".into());
        }
        // into_raw hands FFmpeg the AddRef'd clone; it releases it in its device_free.
        (*hwctx).device = device.clone().into_raw() as *mut _;
        let r = ff::av_hwdevice_ctx_init(buf);
        if r < 0 {
            ff::av_buffer_unref(&mut buf);
            return Err(format!("av_hwdevice_ctx_init: {}", err_str(r)));
        }
        Ok(buf)
    }
}

/// Per (input size, tile size): the video processor, the BGRA tile texture and its staging
/// copy.
struct Vp {
    key: ((u32, u32), (u32, u32)),
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    tile_tex: ID3D11Texture2D,
    output_view: ID3D11VideoProcessorOutputView,
    staging: ID3D11Texture2D,
    /// The source rectangle last set on the processor.
    src: CropPx,
}

fn rect(c: CropPx) -> RECT {
    RECT {
        left: c.x as i32,
        top: c.y as i32,
        right: (c.x + c.w) as i32,
        bottom: (c.y + c.h) as i32,
    }
}

pub(crate) struct HwDecoder {
    dec: Decoder,
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    vdev: ID3D11VideoDevice,
    vctx: ID3D11VideoContext,
    vp: Option<Vp>,
    views: HashMap<(usize, u32), ID3D11VideoProcessorInputView>,
    consecutive_errors: u32,
    awaiting_key: bool,
    aus_without_frame: u32,
    got_frame: bool,
}

// SAFETY: the D3D11 device is created multithread-protected (ID3D10Multithread), FFmpeg's
// context is owned by this value, and a HwDecoder is used by one thread at a time.
unsafe impl Send for HwDecoder {}

impl HwDecoder {
    pub(crate) fn open(device: &ID3D11Device, codec: Codec) -> Result<HwDecoder, String> {
        let dec = Decoder::open(codec, 1, |ctx| {
            // SAFETY: `device` is the live shared device; ctx is allocated but not opened.
            unsafe {
                (*ctx).hw_device_ctx = hw_device_ctx(device)?;
                (*ctx).extra_hw_frames = EXTRA_HW_FRAMES;
                (*ctx).get_format = Some(get_format);
            }
            Ok(())
        })?;
        let vdev: ID3D11VideoDevice = device.cast().map_err(|e| win("ID3D11VideoDevice", &e))?;
        // SAFETY: live device; the call takes no pointer arguments.
        let ctx =
            unsafe { device.GetImmediateContext() }.map_err(|e| win("GetImmediateContext", &e))?;
        let vctx: ID3D11VideoContext = ctx.cast().map_err(|e| win("ID3D11VideoContext", &e))?;
        Ok(HwDecoder {
            dec,
            device: device.clone(),
            ctx,
            vdev,
            vctx,
            vp: None,
            views: HashMap::new(),
            consecutive_errors: 0,
            awaiting_key: true,
            aus_without_frame: 0,
            got_frame: false,
        })
    }

    fn vp_for(&mut self, w: u32, h: u32, tile: TileSize) -> Result<(), String> {
        let key = ((w, h), (tile.w, tile.h));
        if self.vp.as_ref().is_some_and(|vp| vp.key == key) {
            return Ok(());
        }
        self.views.clear();
        self.vp = None;
        let (tw, th) = (tile.w, tile.h);
        let rate = DXGI_RATIONAL {
            Numerator: 15,
            Denominator: 1,
        };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: w,
            InputHeight: h,
            OutputFrameRate: rate,
            OutputWidth: tw,
            OutputHeight: th,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: plain D3D11 object creation with valid descriptors on live interfaces.
        unsafe {
            let enumerator = self
                .vdev
                .CreateVideoProcessorEnumerator(&content)
                .map_err(|e| win("CreateVideoProcessorEnumerator", &e))?;
            let processor = self
                .vdev
                .CreateVideoProcessor(&enumerator, 0)
                .map_err(|e| win("CreateVideoProcessor", &e))?;
            let mut desc = D3D11_TEXTURE2D_DESC {
                Width: tw,
                Height: th,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut tile_tex = None;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut tile_tex))
                .map_err(|e| win("CreateTexture2D(tile)", &e))?;
            let tile_tex = tile_tex.ok_or("CreateTexture2D(tile) returned nothing")?;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut staging))
                .map_err(|e| win("CreateTexture2D(staging)", &e))?;
            let staging = staging.ok_or("CreateTexture2D(staging) returned nothing")?;
            let ovd = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut output_view = None;
            self.vdev
                .CreateVideoProcessorOutputView(
                    &tile_tex,
                    &enumerator,
                    &ovd,
                    Some(&mut output_view),
                )
                .map_err(|e| win("CreateVideoProcessorOutputView", &e))?;
            let output_view =
                output_view.ok_or("CreateVideoProcessorOutputView returned nothing")?;
            self.vctx.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            self.vctx.VideoProcessorSetStreamColorSpace(
                &processor,
                0,
                &D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                    _bitfield: STREAM_BT709_STUDIO,
                },
            );
            self.vctx.VideoProcessorSetOutputColorSpace(
                &processor,
                &D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                    _bitfield: OUTPUT_RGB_FULL,
                },
            );
            self.vctx
                .VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            // The pool texture can be padded beyond the visible size; only blit the picture.
            let src = CropPx::full((w, h));
            self.vctx
                .VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&rect(src)));
            self.vp = Some(Vp {
                key,
                enumerator,
                processor,
                tile_tex,
                output_view,
                staging,
                src,
            });
        }
        Ok(())
    }

    /// Blits the `crop` of the current decoded D3D11 frame to the tile texture and reads it
    /// back into `dst` (packed BGRA, stride `tile.w * 4`). The video processor's own scaler
    /// runs either way; `sharp` has no effect here (ADR-0053).
    fn convert(&mut self, dst: &mut [u8], scale: Scale) -> Result<(), String> {
        let tile = scale.tile;
        let frame = self.dec.frame();
        // SAFETY: receive() returned Frame; for AV_PIX_FMT_D3D11, data[0] is the
        // ID3D11Texture2D and data[1] the array slice (FFmpeg pixdesc docs).
        let (w, h, fmt, tex_ptr, slice) = unsafe {
            let f = &*frame;
            (
                f.width as u32,
                f.height as u32,
                f.format,
                f.data[0] as *mut c_void,
                f.data[1] as usize as u32,
            )
        };
        if fmt != ff::AVPixelFormat::AV_PIX_FMT_D3D11 as i32 {
            return Err(format!("decoder returned pixel format {fmt}, not D3D11"));
        }
        self.vp_for(w, h, tile)?;
        if let Some(vp) = self.vp.as_mut()
            && vp.src != scale.crop
        {
            // SAFETY: live processor; the rectangle lies inside the picture (crop_px).
            unsafe {
                self.vctx.VideoProcessorSetStreamSourceRect(
                    &vp.processor,
                    0,
                    true,
                    Some(&rect(scale.crop)),
                )
            };
            vp.src = scale.crop;
        }
        let key = (tex_ptr as usize, slice);
        if !self.views.contains_key(&key) {
            if self.views.len() >= INPUT_VIEW_CACHE_MAX {
                self.views.clear();
            }
            // SAFETY: tex_ptr is FFmpeg's live texture for this frame; views AddRef it.
            let tex = unsafe { ID3D11Texture2D::from_raw_borrowed(&tex_ptr) }
                .ok_or("null D3D11 texture")?;
            let ivd = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV {
                        MipSlice: 0,
                        ArraySlice: slice,
                    },
                },
            };
            let vp = self.vp.as_ref().ok_or("no video processor")?;
            let mut view = None;
            // SAFETY: valid resource, enumerator and descriptor.
            unsafe {
                self.vdev
                    .CreateVideoProcessorInputView(tex, &vp.enumerator, &ivd, Some(&mut view))
                    .map_err(|e| win("CreateVideoProcessorInputView", &e))?
            };
            self.views.insert(
                key,
                view.ok_or("CreateVideoProcessorInputView returned nothing")?,
            );
        }
        let vp = self.vp.as_ref().ok_or("no video processor")?;
        let streams = [D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            OutputIndex: 0,
            InputFrameOrField: 0,
            PastFrames: 0,
            FutureFrames: 0,
            ppPastSurfaces: ptr::null_mut(),
            pInputSurface: ManuallyDrop::new(self.views.get(&key).cloned()),
            ppFutureSurfaces: ptr::null_mut(),
            ppPastSurfacesRight: ptr::null_mut(),
            pInputSurfaceRight: ManuallyDrop::new(None),
            ppFutureSurfacesRight: ptr::null_mut(),
        }];
        // SAFETY: processor, output view and input view are live and belong to this device.
        let blt = unsafe {
            self.vctx
                .VideoProcessorBlt(&vp.processor, &vp.output_view, 0, &streams)
        };
        let [s] = streams;
        drop(ManuallyDrop::into_inner(s.pInputSurface));
        blt.map_err(|e| win("VideoProcessorBlt", &e))?;

        let row_bytes = tile.w as usize * 4;
        // SAFETY: staging is CPU-readable; Map gives pData valid for RowPitch * height bytes.
        unsafe {
            self.ctx.CopyResource(&vp.staging, &vp.tile_tex);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx
                .Map(&vp.staging, 0, D3D11_MAP_READ, 0, Some(&mut m))
                .map_err(|e| win("Map(staging)", &e))?;
            copy_rows(
                m.pData as *const u8,
                m.RowPitch as usize,
                dst,
                row_bytes,
                tile.h as usize,
            );
            self.ctx.Unmap(&vp.staging, 0);
        }
        Ok(())
    }

    fn decode_inner(&mut self, au: &AccessUnit, out: &mut Output<'_>) -> Result<(), String> {
        self.dec.send(&au.data)?;
        loop {
            match self.dec.receive()? {
                Recv::Again | Recv::Eof => return Ok(()),
                Recv::Frame => {}
            }
            self.got_frame = true;
            crate::d3d::fault_tick();
            // SAFETY: receive() returned Frame, so frame() holds a decoded picture.
            let (src, sar) = unsafe {
                let f = &*self.dec.frame();
                let sar = f.sample_aspect_ratio;
                ((f.width as u32, f.height as u32), (sar.num, sar.den))
            };
            out.deliver(src, sar, |dst, scale| self.convert(dst, scale))?;
        }
    }
}

impl TileDecoder for HwDecoder {
    fn path(&self) -> DecodePath {
        DecodePath::Hw
    }

    fn produced_frame(&self) -> bool {
        self.got_frame
    }

    fn decode(&mut self, au: &AccessUnit, out: &mut Output<'_>) -> Result<(), String> {
        if self.awaiting_key && !au.is_key {
            out.skipped();
            return Ok(());
        }
        self.awaiting_key = false;
        let res = self.decode_inner(au, out);
        if !self.got_frame {
            self.aus_without_frame += 1;
            if self.aus_without_frame >= MAX_AUS_WITHOUT_FRAME {
                return Err(format!(
                    "D3D11VA produced no frame after {MAX_AUS_WITHOUT_FRAME} access units"
                ));
            }
        }
        match res {
            Ok(()) => {
                self.consecutive_errors = 0;
                Ok(())
            }
            Err(e) => {
                tracing::debug!(error = %e, "D3D11VA decode error");
                // Before the first frame any error means this GPU cannot decode the stream.
                if !self.got_frame {
                    return Err(e);
                }
                self.consecutive_errors += 1;
                if self.consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                    return Err(format!(
                        "{MAX_CONSECUTIVE_ERRORS} decode errors in a row, last: {e}"
                    ));
                }
                Ok(())
            }
        }
    }

    fn snapshot_jpeg(&mut self, quality: u8) -> Option<Result<Vec<u8>, String>> {
        self.dec.snapshot_jpeg(quality)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_rows_honours_row_pitch() {
        let (row, rows, pitch) = (3840usize, 540usize, 4096usize);
        let mut src = vec![0xEEu8; pitch * rows];
        for y in 0..rows {
            src[y * pitch..y * pitch + row].fill(y as u8);
        }
        let mut dst = vec![0u8; row * rows];
        // SAFETY: src holds rows * pitch bytes.
        unsafe { copy_rows(src.as_ptr(), pitch, &mut dst, row, rows) };
        for y in 0..rows {
            assert!(
                dst[y * row..(y + 1) * row].iter().all(|&b| b == y as u8),
                "row {y}"
            );
        }
    }

    #[test]
    fn decoder_profile_matches_d3d_table() {
        assert_eq!(
            decoder_profile(Codec::H264, Profile::Other),
            Some((D3D11_DECODER_PROFILE_H264_VLD_NOFGT, DXGI_FORMAT_NV12))
        );
        assert_eq!(
            decoder_profile(Codec::H265, Profile::HevcMain10),
            Some((D3D11_DECODER_PROFILE_HEVC_VLD_MAIN10, DXGI_FORMAT_P010))
        );
        assert_eq!(decoder_profile(Codec::H265, Profile::Other), None);
    }

    #[test]
    fn probe_without_device_declines() {
        let p = DeviceProbe(None);
        assert!(p.adapter().is_err());
        assert!(!p.supports(Codec::H264, Profile::H264High, 1280, 720));
    }
}
