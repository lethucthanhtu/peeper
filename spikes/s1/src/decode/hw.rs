//! D3D11VA decode → `VideoProcessorBlt` scale to a tile-sized BGRA texture → staging
//! readback into a pooled buffer. Never falls back to the CPU path.
use super::d3d11::GpuDevice;
use super::ff::{Decoder, Recv};
use super::{DecodePath, Knobs, TileDecoder, TileSize};
use crate::frame::{BufPool, DecodedFrame};
use crate::metrics::TileStats;
use crate::rtsp::{AccessUnit, StreamInfo};
use anyhow::{Context, Result, bail};
use ffmpeg_sys_next as ff;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::core::Interface;

/// Consecutive failed access units after which the decoder gives up.
const MAX_CONSECUTIVE_ERRORS: u32 = 50;
/// Access units sent without any decoded frame after which opening counts as failed.
const MAX_AUS_WITHOUT_FRAME: u32 = 30;
/// Safety bound on cached input views; FFmpeg's surface pool is far smaller.
const INPUT_VIEW_CACHE_MAX: usize = 64;

/// D3D11_VIDEO_PROCESSOR_COLOR_SPACE bits: YCbCr_Matrix (bit 2) = BT.709,
/// Nominal_Range (bits 4-5) = 1 (16-235 studio range).
const STREAM_BT709_STUDIO: u32 = 1 << 2 | 1 << 4;
/// Usage = playback, RGB_Range (bit 1) = 0 (full 0-255).
const OUTPUT_RGB_FULL: u32 = 0;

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

/// Per input size: the video processor, the BGRA tile texture and its staging copy.
struct Vp {
    in_size: (u32, u32),
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    tile_tex: ID3D11Texture2D,
    output_view: ID3D11VideoProcessorOutputView,
    staging: ID3D11Texture2D,
}

pub struct HwDecoder {
    dec: Decoder,
    dev: Arc<GpuDevice>,
    vdev: ID3D11VideoDevice,
    vctx: ID3D11VideoContext,
    vp: Option<Vp>,
    views: HashMap<(usize, u32), ID3D11VideoProcessorInputView>,
    tile: TileSize,
    stats: Arc<TileStats>,
    seq: u64,
    consecutive_errors: u32,
    awaiting_key: bool,
    aus_without_frame: u32,
    got_frame: bool,
}

// SAFETY: the D3D11 device is created multithread-protected (ID3D10Multithread), FFmpeg's
// context is owned by this value, and a HwDecoder is used by one thread at a time.
unsafe impl Send for HwDecoder {}

pub fn open_hw_concrete(
    dev: &Arc<GpuDevice>,
    info: &StreamInfo,
    tile: TileSize,
    knobs: &Knobs,
    stats: Arc<TileStats>,
) -> Result<HwDecoder> {
    let extra = knobs.extra_hw_frames;
    let dec = Decoder::open(info.codec, 1, &info.extradata, |ctx| {
        // SAFETY: ctx is a freshly allocated, not yet opened codec context.
        unsafe {
            let r = ff::av_buffer_ref(dev.hw_device_ref());
            if r.is_null() {
                bail!("av_buffer_ref(hw_device_ctx) failed");
            }
            (*ctx).hw_device_ctx = r;
            (*ctx).extra_hw_frames = extra;
            (*ctx).get_format = Some(get_format);
        }
        Ok(())
    })
    .context("open D3D11VA decoder")?;
    let vdev: ID3D11VideoDevice = dev.device.cast().context("ID3D11VideoDevice")?;
    let vctx: ID3D11VideoContext = dev.context.cast().context("ID3D11VideoContext")?;
    Ok(HwDecoder {
        dec,
        dev: dev.clone(),
        vdev,
        vctx,
        vp: None,
        views: HashMap::new(),
        tile,
        stats,
        seq: 0,
        consecutive_errors: 0,
        awaiting_key: true,
        aus_without_frame: 0,
        got_frame: false,
    })
}

impl HwDecoder {
    pub fn input_view_cache_len(&self) -> usize {
        self.views.len()
    }

    fn vp_for(&mut self, w: u32, h: u32) -> Result<()> {
        if self.vp.as_ref().is_some_and(|vp| vp.in_size == (w, h)) {
            return Ok(());
        }
        self.views.clear();
        self.vp = None;
        let (tw, th) = (self.tile.width, self.tile.height);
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
        // SAFETY: plain D3D11 object creation with valid descriptors.
        unsafe {
            let enumerator = self.vdev.CreateVideoProcessorEnumerator(&content)?;
            let processor = self.vdev.CreateVideoProcessor(&enumerator, 0)?;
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
            self.dev
                .device
                .CreateTexture2D(&desc, None, Some(&mut tile_tex))?;
            let tile_tex = tile_tex.context("CreateTexture2D(tile)")?;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut staging = None;
            self.dev
                .device
                .CreateTexture2D(&desc, None, Some(&mut staging))?;
            let staging = staging.context("CreateTexture2D(staging)")?;
            let ovd = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut output_view = None;
            self.vdev.CreateVideoProcessorOutputView(
                &tile_tex,
                &enumerator,
                &ovd,
                Some(&mut output_view),
            )?;
            let output_view = output_view.context("CreateVideoProcessorOutputView")?;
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
            let src = RECT {
                left: 0,
                top: 0,
                right: w as i32,
                bottom: h as i32,
            };
            self.vctx
                .VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&src));
            self.vp = Some(Vp {
                in_size: (w, h),
                enumerator,
                processor,
                tile_tex,
                output_view,
                staging,
            });
        }
        Ok(())
    }

    /// Blits the current decoded D3D11 frame to the tile texture and reads it back into `dst`.
    fn convert(&mut self, dst: &mut [u8]) -> Result<()> {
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
            bail!("decoder returned pixel format {fmt}, not D3D11");
        }
        self.vp_for(w, h)?;
        let key = (tex_ptr as usize, slice);
        if !self.views.contains_key(&key) {
            if self.views.len() >= INPUT_VIEW_CACHE_MAX {
                self.views.clear();
            }
            // SAFETY: tex_ptr is FFmpeg's live texture for this frame; views AddRef it.
            let tex = unsafe { ID3D11Texture2D::from_raw_borrowed(&tex_ptr) }
                .context("null D3D11 texture")?;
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
            let vp = self.vp.as_ref().expect("vp_for succeeded");
            let mut view = None;
            // SAFETY: valid resource, enumerator and descriptor.
            unsafe {
                self.vdev.CreateVideoProcessorInputView(
                    tex,
                    &vp.enumerator,
                    &ivd,
                    Some(&mut view),
                )?
            };
            self.views
                .insert(key, view.context("CreateVideoProcessorInputView")?);
        }
        let vp = self.vp.as_ref().expect("vp_for succeeded");
        let streams = [D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            OutputIndex: 0,
            InputFrameOrField: 0,
            PastFrames: 0,
            FutureFrames: 0,
            ppPastSurfaces: ptr::null_mut(),
            pInputSurface: ManuallyDrop::new(Some(self.views[&key].clone())),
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
        blt.context("VideoProcessorBlt")?;

        let row_bytes = self.tile.width as usize * 4;
        let t0 = Instant::now();
        let ctx = &self.dev.context;
        // SAFETY: staging is CPU-readable; Map gives pData valid for RowPitch * height bytes.
        unsafe {
            ctx.CopyResource(&vp.staging, &vp.tile_tex);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&vp.staging, 0, D3D11_MAP_READ, 0, Some(&mut m))
                .context("Map(staging)")?;
            copy_rows(
                m.pData as *const u8,
                m.RowPitch as usize,
                dst,
                row_bytes,
                self.tile.height as usize,
            );
            ctx.Unmap(&vp.staging, 0);
        }
        self.stats
            .copy_nanos
            .fetch_add(t0.elapsed().as_nanos() as u64, Relaxed);
        Ok(())
    }

    fn decode_inner(
        &mut self,
        au: &AccessUnit,
        pool: &Arc<BufPool>,
        sink: &mut dyn FnMut(DecodedFrame),
    ) -> Result<()> {
        self.dec.send(&au.data)?;
        loop {
            match self.dec.receive()? {
                Recv::Again | Recv::Eof => return Ok(()),
                Recv::Frame => {}
            }
            self.got_frame = true;
            self.stats.frames_decoded.fetch_add(1, Relaxed);
            let Some(mut buf) = pool.get() else {
                self.stats.frames_dropped_nobuf.fetch_add(1, Relaxed);
                continue;
            };
            self.convert(&mut buf)?;
            let decoded_at = Instant::now();
            let _ = self.stats.first_frame_at.set(decoded_at);
            self.seq += 1;
            sink(DecodedFrame {
                seq: self.seq,
                width: self.tile.width,
                height: self.tile.height,
                stride: self.tile.width * 4,
                data: buf,
                recv_at: au.recv_at,
                decoded_at,
            });
        }
    }
}

impl TileDecoder for HwDecoder {
    fn path(&self) -> DecodePath {
        DecodePath::D3d11va
    }

    fn decode(
        &mut self,
        au: &AccessUnit,
        pool: &Arc<BufPool>,
        sink: &mut dyn FnMut(DecodedFrame),
    ) -> Result<()> {
        if self.awaiting_key && !au.is_key {
            self.stats.aus_skipped.fetch_add(1, Relaxed);
            return Ok(());
        }
        self.awaiting_key = false;
        let res = self.decode_inner(au, pool, sink);
        if !self.got_frame {
            self.aus_without_frame += 1;
            if self.aus_without_frame >= MAX_AUS_WITHOUT_FRAME {
                bail!("D3D11VA produced no frame after {MAX_AUS_WITHOUT_FRAME} access units");
            }
        }
        match res {
            Ok(()) => {
                self.consecutive_errors = 0;
                Ok(())
            }
            Err(e) => {
                self.stats.decode_errors.fetch_add(1, Relaxed);
                self.consecutive_errors += 1;
                if self.consecutive_errors >= MAX_CONSECUTIVE_ERRORS {
                    bail!("{MAX_CONSECUTIVE_ERRORS} decode errors in a row, last: {e:#}");
                }
                Ok(())
            }
        }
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
}
