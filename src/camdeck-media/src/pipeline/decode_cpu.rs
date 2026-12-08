//! FFmpeg software decode and the shared FFmpeg wrappers.
//!
//! Ported from spike S1 (`decode/ff.rs`, `decode/cpu.rs`): thin unsafe wrappers over
//! `ffmpeg-sys-next` (decoder context, packet and frame, swscale), the CPU decoder
//! (`thread_count = 2`, one `sws_scale` straight into the pooled BGRA buffer) and the
//! full-resolution JPEG snapshot that both decode paths share.

use std::ffi::{c_char, c_int};
use std::ptr;
use std::sync::Once;
use std::time::Instant;

use camdeck_core::caps::Codec;
use ffmpeg_sys_next as ff;

use super::sharp::SharpGovernor;
use super::{AccessUnit, CropPx, Output, TileDecoder};
use crate::path::DecodePath;

/// Consecutive failed access units after which a decoder gives up.
pub const MAX_CONSECUTIVE_ERRORS: u32 = 50;
/// FFmpeg decode threads on the CPU path (slice threading, no extra latency).
pub const CPU_THREADS: u32 = 2;

/// Quiets FFmpeg's logger once per process.
pub(crate) fn init() {
    static ONCE: Once = Once::new();
    // SAFETY: plain global setter with no preconditions.
    ONCE.call_once(|| unsafe { ff::av_log_set_level(ff::AV_LOG_ERROR) });
}

pub(crate) fn err_str(code: c_int) -> String {
    let mut buf = [0 as c_char; 128];
    // SAFETY: buf is writable for its full length; av_strerror always NUL-terminates.
    unsafe {
        ff::av_strerror(code, buf.as_mut_ptr(), buf.len());
        std::ffi::CStr::from_ptr(buf.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

fn averror_eagain() -> c_int {
    -ff::EAGAIN
}

/// An FFmpeg packet length: `av_new_packet` takes a `c_int`, so a larger buffer is an error
/// rather than a silently wrapped (negative or short) size.
pub(crate) fn packet_len(len: usize) -> Result<c_int, String> {
    c_int::try_from(len).map_err(|_| format!("packet of {len} bytes is too large for FFmpeg"))
}

pub(crate) enum Recv {
    Frame,
    Again,
    Eof,
}

/// An opened `AVCodecContext` plus one reusable packet, the current frame and a reference
/// to the latest decoded frame (kept for snapshots).
pub(crate) struct Decoder {
    ctx: *mut ff::AVCodecContext,
    pkt: *mut ff::AVPacket,
    frame: *mut ff::AVFrame,
    latest: *mut ff::AVFrame,
}

// SAFETY: the context, packet and frames are owned exclusively by this value and only used
// from whichever single thread holds it.
unsafe impl Send for Decoder {}

impl Decoder {
    /// `configure` runs on the allocated context before `avcodec_open2` (hw device setup).
    pub(crate) fn open(
        codec: Codec,
        threads: u32,
        configure: impl FnOnce(*mut ff::AVCodecContext) -> Result<(), String>,
    ) -> Result<Decoder, String> {
        init();
        let id = match codec {
            Codec::H264 => ff::AVCodecID::AV_CODEC_ID_H264,
            Codec::H265 => ff::AVCodecID::AV_CODEC_ID_HEVC,
        };
        // SAFETY: standard FFmpeg allocation sequence; every pointer is checked before use,
        // and a partially built Decoder frees what it holds in Drop.
        unsafe {
            let dec = ff::avcodec_find_decoder(id);
            if dec.is_null() {
                return Err(format!("FFmpeg has no {codec:?} decoder"));
            }
            let me = Decoder {
                ctx: ff::avcodec_alloc_context3(dec),
                pkt: ff::av_packet_alloc(),
                frame: ff::av_frame_alloc(),
                latest: ff::av_frame_alloc(),
            };
            if me.ctx.is_null() || me.pkt.is_null() || me.frame.is_null() || me.latest.is_null() {
                return Err("FFmpeg allocation failed".into());
            }
            (*me.ctx).thread_count = threads as c_int;
            // Frame threading adds a frame of latency and a frame-sized buffer per thread.
            (*me.ctx).thread_type = ff::FF_THREAD_SLICE as c_int;
            // FrameFormat::SIMPLE carries the parameter sets in-band: no extradata.
            configure(me.ctx)?;
            let r = ff::avcodec_open2(me.ctx, dec, ptr::null_mut());
            if r < 0 {
                return Err(format!("avcodec_open2: {}", err_str(r)));
            }
            Ok(me)
        }
    }

    /// Sends one Annex B access unit.
    pub(crate) fn send(&mut self, data: &[u8]) -> Result<(), String> {
        let len = packet_len(data.len())?;
        // SAFETY: pkt is owned; av_new_packet allocates `len` bytes plus zeroed padding.
        unsafe {
            ff::av_packet_unref(self.pkt);
            let r = ff::av_new_packet(self.pkt, len);
            if r < 0 {
                return Err(format!("av_new_packet: {}", err_str(r)));
            }
            ptr::copy_nonoverlapping(data.as_ptr(), (*self.pkt).data, data.len());
            let r = ff::avcodec_send_packet(self.ctx, self.pkt);
            ff::av_packet_unref(self.pkt);
            if r < 0 {
                return Err(format!("avcodec_send_packet: {}", err_str(r)));
            }
        }
        Ok(())
    }

    /// On `Recv::Frame` the decoded picture is in [`Decoder::frame`] until the next call,
    /// and [`Decoder::latest`] references it until the next frame.
    pub(crate) fn receive(&mut self) -> Result<Recv, String> {
        // SAFETY: ctx and frame are owned and valid.
        let r = unsafe {
            ff::av_frame_unref(self.frame);
            ff::avcodec_receive_frame(self.ctx, self.frame)
        };
        match r {
            0 => {
                // SAFETY: both frames are owned; `frame` holds a decoded picture.
                unsafe {
                    ff::av_frame_unref(self.latest);
                    // A failed ref only costs the snapshot of this frame.
                    let _ = ff::av_frame_ref(self.latest, self.frame);
                }
                Ok(Recv::Frame)
            }
            r if r == averror_eagain() => Ok(Recv::Again),
            r if r == ff::AVERROR_EOF => Ok(Recv::Eof),
            r => Err(format!("avcodec_receive_frame: {}", err_str(r))),
        }
    }

    pub(crate) fn frame(&self) -> *mut ff::AVFrame {
        self.frame
    }

    /// The latest decoded frame as a full-resolution JPEG; `None` before the first frame.
    pub(crate) fn snapshot_jpeg(&self, quality: u8) -> Option<Result<Vec<u8>, String>> {
        // SAFETY: `latest` is owned; it is either empty (no buffers) or a decoded frame.
        unsafe {
            if (*self.latest).buf[0].is_null() {
                return None;
            }
            Some(encode_jpeg(self.latest, quality))
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the free functions accept pointers to null and null them out.
        unsafe {
            ff::av_frame_free(&mut self.latest);
            ff::av_frame_free(&mut self.frame);
            ff::av_packet_free(&mut self.pkt);
            ff::avcodec_free_context(&mut self.ctx);
        }
    }
}

/// A cached swscale context converting any decoded software frame to packed BGRA.
pub(crate) struct Scaler {
    ctx: *mut ff::SwsContext,
    /// Scratch reference for crop-aware scaling; holds no buffers between calls.
    view: *mut ff::AVFrame,
}

// SAFETY: owned exclusively, used from one thread at a time.
unsafe impl Send for Scaler {}

impl Default for Scaler {
    fn default() -> Self {
        Scaler {
            ctx: ptr::null_mut(),
            view: ptr::null_mut(),
        }
    }
}

impl Scaler {
    /// Scales the `crop` pixels of `frame` (a software frame) into `dst`, packed BGRA
    /// `width`x`height`, stride `width * 4`; Lanczos when `sharp`, else bilinear.
    ///
    /// # Safety
    /// `frame` must point to a valid decoded software `AVFrame`.
    pub(crate) unsafe fn scale_crop(
        &mut self,
        frame: *const ff::AVFrame,
        dst: &mut [u8],
        width: u32,
        height: u32,
        crop: CropPx,
        sharp: bool,
    ) -> Result<(), String> {
        // SAFETY: caller guarantees frame.
        let (fw, fh) = unsafe { ((*frame).width as u32, (*frame).height as u32) };
        if crop.is_full((fw, fh)) {
            // SAFETY: forwarded caller guarantee.
            return unsafe { self.scale_flags(frame, dst, width, height, sharp) };
        }
        // SAFETY: `view` is a fresh reference to `frame`'s buffers; cropping only moves its
        // plane pointers and is undone by the unref below, before `frame` changes.
        unsafe {
            if self.view.is_null() {
                self.view = ff::av_frame_alloc();
                if self.view.is_null() {
                    return Err("av_frame_alloc failed".into());
                }
            }
            let r = ff::av_frame_ref(self.view, frame);
            if r < 0 {
                return Err(format!("av_frame_ref: {}", err_str(r)));
            }
            let v = &mut *self.view;
            v.crop_left = crop.x as usize;
            v.crop_top = crop.y as usize;
            v.crop_right = (fw - crop.x - crop.w) as usize;
            v.crop_bottom = (fh - crop.y - crop.h) as usize;
            let r = ff::av_frame_apply_cropping(self.view, ff::AV_FRAME_CROP_UNALIGNED as c_int);
            let out = if r < 0 {
                Err(format!("av_frame_apply_cropping: {}", err_str(r)))
            } else {
                self.scale_flags(self.view, dst, width, height, sharp)
            };
            ff::av_frame_unref(self.view);
            out
        }
    }

    unsafe fn scale_flags(
        &mut self,
        frame: *const ff::AVFrame,
        dst: &mut [u8],
        width: u32,
        height: u32,
        sharp: bool,
    ) -> Result<(), String> {
        let stride = width as usize * 4;
        if dst.len() < stride * height as usize {
            return Err(format!(
                "destination buffer too small for {width}x{height} BGRA"
            ));
        }
        // SAFETY: caller guarantees frame; AVFrame.format is an AVPixelFormat value written
        // by FFmpeg itself; dst was length-checked above.
        unsafe {
            let f = &*frame;
            let src_fmt = std::mem::transmute::<c_int, ff::AVPixelFormat>(f.format);
            self.ctx = ff::sws_getCachedContext(
                self.ctx,
                f.width,
                f.height,
                src_fmt,
                width as c_int,
                height as c_int,
                ff::AVPixelFormat::AV_PIX_FMT_BGRA,
                if sharp {
                    ff::SwsFlags::SWS_LANCZOS as c_int
                } else {
                    ff::SwsFlags::SWS_BILINEAR as c_int
                },
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            );
            if self.ctx.is_null() {
                return Err(format!(
                    "sws_getCachedContext failed for format {}",
                    f.format
                ));
            }
            let dst_planes: [*mut u8; 4] = [
                dst.as_mut_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            ];
            let dst_stride: [c_int; 4] = [stride as c_int, 0, 0, 0];
            let h = ff::sws_scale(
                self.ctx,
                f.data.as_ptr() as *const *const u8,
                f.linesize.as_ptr(),
                0,
                f.height,
                dst_planes.as_ptr(),
                dst_stride.as_ptr(),
            );
            if h <= 0 {
                return Err(format!("sws_scale returned {h}"));
            }
        }
        Ok(())
    }
}

impl Drop for Scaler {
    fn drop(&mut self) {
        // SAFETY: both free functions accept null.
        unsafe {
            ff::sws_freeContext(self.ctx);
            ff::av_frame_free(&mut self.view);
        }
    }
}

/// Frees an `AVFrame` on drop.
struct FrameBox(*mut ff::AVFrame);

impl Drop for FrameBox {
    fn drop(&mut self) {
        // SAFETY: av_frame_free accepts null and nulls the pointer.
        unsafe { ff::av_frame_free(&mut self.0) }
    }
}

/// Frees a codec context on drop.
struct CtxBox(*mut ff::AVCodecContext);

impl Drop for CtxBox {
    fn drop(&mut self) {
        // SAFETY: avcodec_free_context accepts null and nulls the pointer.
        unsafe { ff::avcodec_free_context(&mut self.0) }
    }
}

/// MJPEG `qscale` (2 best .. 31 worst) for a 1..=100 quality.
pub(crate) fn jpeg_qscale(quality: u8) -> c_int {
    let q = c_int::from(quality.clamp(1, 100));
    2 + (100 - q) * 29 / 100
}

/// Encodes a decoded frame (software, or `AV_PIX_FMT_D3D11` via `av_hwframe_transfer_data`)
/// as a full-resolution baseline JPEG: `sws_scale` to full-range YUV 4:2:0, then FFmpeg's
/// `mjpeg` encoder.
///
/// # Safety
/// `src` must point to a valid decoded `AVFrame`.
pub(crate) unsafe fn encode_jpeg(src: *const ff::AVFrame, quality: u8) -> Result<Vec<u8>, String> {
    // SAFETY: caller guarantees `src`; every FFmpeg object below is owned by a guard and
    // checked before use.
    unsafe {
        let mut src = src;
        let sw = FrameBox(ff::av_frame_alloc());
        if sw.0.is_null() {
            return Err("FFmpeg allocation failed".into());
        }
        if (*src).format == ff::AVPixelFormat::AV_PIX_FMT_D3D11 as c_int {
            let r = ff::av_hwframe_transfer_data(sw.0, src, 0);
            if r < 0 {
                return Err(format!("av_hwframe_transfer_data: {}", err_str(r)));
            }
            src = sw.0;
        }
        let (w, h) = ((*src).width, (*src).height);
        let yuv_fmt = ff::AVPixelFormat::AV_PIX_FMT_YUV420P;

        let yuv = FrameBox(ff::av_frame_alloc());
        if yuv.0.is_null() {
            return Err("FFmpeg allocation failed".into());
        }
        (*yuv.0).format = yuv_fmt as c_int;
        (*yuv.0).width = w;
        (*yuv.0).height = h;
        (*yuv.0).color_range = ff::AVColorRange::AVCOL_RANGE_JPEG;
        let r = ff::av_frame_get_buffer(yuv.0, 0);
        if r < 0 {
            return Err(format!("av_frame_get_buffer: {}", err_str(r)));
        }

        let src_fmt = std::mem::transmute::<c_int, ff::AVPixelFormat>((*src).format);
        let sws = ff::sws_getContext(
            w,
            h,
            src_fmt,
            w,
            h,
            yuv_fmt,
            ff::SwsFlags::SWS_BICUBIC as c_int,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        );
        if sws.is_null() {
            return Err(format!(
                "sws_getContext failed for format {}",
                (*src).format
            ));
        }
        // Studio-range decoder output, full-range JPEG output.
        let mut inv_table: *mut c_int = ptr::null_mut();
        let mut table: *mut c_int = ptr::null_mut();
        let (mut src_range, mut dst_range) = (0, 0);
        let (mut brightness, mut contrast, mut saturation) = (0, 0, 0);
        if ff::sws_getColorspaceDetails(
            sws,
            &mut inv_table,
            &mut src_range,
            &mut table,
            &mut dst_range,
            &mut brightness,
            &mut contrast,
            &mut saturation,
        ) >= 0
        {
            ff::sws_setColorspaceDetails(
                sws, inv_table, src_range, table, 1, brightness, contrast, saturation,
            );
        }
        let rows = ff::sws_scale(
            sws,
            (*src).data.as_ptr() as *const *const u8,
            (*src).linesize.as_ptr(),
            0,
            h,
            (*yuv.0).data.as_ptr(),
            (*yuv.0).linesize.as_ptr(),
        );
        ff::sws_freeContext(sws);
        if rows <= 0 {
            return Err(format!("sws_scale returned {rows}"));
        }

        let enc = ff::avcodec_find_encoder(ff::AVCodecID::AV_CODEC_ID_MJPEG);
        if enc.is_null() {
            return Err("FFmpeg has no mjpeg encoder".into());
        }
        let ctx = CtxBox(ff::avcodec_alloc_context3(enc));
        if ctx.0.is_null() {
            return Err("FFmpeg allocation failed".into());
        }
        let lambda = jpeg_qscale(quality) * ff::FF_QP2LAMBDA as c_int;
        (*ctx.0).width = w;
        (*ctx.0).height = h;
        (*ctx.0).pix_fmt = yuv_fmt;
        (*ctx.0).color_range = ff::AVColorRange::AVCOL_RANGE_JPEG;
        (*ctx.0).time_base = ff::AVRational { num: 1, den: 25 };
        (*ctx.0).flags |= ff::AV_CODEC_FLAG_QSCALE as c_int;
        (*ctx.0).global_quality = lambda;
        (*ctx.0).thread_count = 1;
        let r = ff::avcodec_open2(ctx.0, enc, ptr::null_mut());
        if r < 0 {
            return Err(format!("avcodec_open2(mjpeg): {}", err_str(r)));
        }
        (*yuv.0).quality = lambda;
        (*yuv.0).pts = 0;
        let r = ff::avcodec_send_frame(ctx.0, yuv.0);
        if r < 0 {
            return Err(format!("avcodec_send_frame(mjpeg): {}", err_str(r)));
        }
        let pkt = ff::av_packet_alloc();
        if pkt.is_null() {
            return Err("FFmpeg allocation failed".into());
        }
        let r = ff::avcodec_receive_packet(ctx.0, pkt);
        let out = if r < 0 {
            Err(format!("avcodec_receive_packet(mjpeg): {}", err_str(r)))
        } else {
            Ok(std::slice::from_raw_parts((*pkt).data, (*pkt).size as usize).to_vec())
        };
        let mut pkt = pkt;
        ff::av_packet_free(&mut pkt);
        out
    }
}

/// FFmpeg software decode, then one `sws_scale` into the pooled BGRA buffer.
pub(crate) struct CpuDecoder {
    dec: Decoder,
    scaler: Scaler,
    sharp: SharpGovernor,
    consecutive_errors: u32,
    /// True until the first keyframe: a mid-GOP join cannot decode P-frames yet.
    awaiting_key: bool,
    got_frame: bool,
}

impl CpuDecoder {
    pub(crate) fn open(codec: Codec) -> Result<CpuDecoder, String> {
        let dec = Decoder::open(codec, CPU_THREADS, |_| Ok(()))?;
        Ok(CpuDecoder {
            dec,
            scaler: Scaler::default(),
            sharp: SharpGovernor::default(),
            consecutive_errors: 0,
            awaiting_key: true,
            got_frame: false,
        })
    }

    fn decode_inner(&mut self, au: &AccessUnit, out: &mut Output<'_>) -> Result<(), String> {
        self.dec.send(&au.data)?;
        loop {
            match self.dec.receive()? {
                Recv::Again | Recv::Eof => return Ok(()),
                Recv::Frame => {}
            }
            let frame = self.dec.frame();
            self.got_frame = true;
            // SAFETY: receive() returned Frame, so `frame` holds a decoded picture.
            let (src, sar) = unsafe {
                let f = &*frame;
                let sar = f.sample_aspect_ratio;
                ((f.width as u32, f.height as u32), (sar.num, sar.den))
            };
            let scaler = &mut self.scaler;
            let lanczos_ok = self.sharp.allows(Instant::now());
            out.deliver(src, sar, |dst, s| {
                let (tile, sharp) = (s.tile, s.sharp && lanczos_ok);
                // SAFETY: receive() returned Frame, so `frame` holds a decoded software frame.
                unsafe { scaler.scale_crop(frame, dst, tile.w, tile.h, s.crop, sharp) }
            })?;
        }
    }
}

impl TileDecoder for CpuDecoder {
    fn path(&self) -> DecodePath {
        DecodePath::Cpu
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
        let start = Instant::now();
        let res = self.decode_inner(au, out);
        let now = Instant::now();
        self.sharp
            .observe(now, now - start, au.pts_us, out.dropped());
        match res {
            Ok(()) => {
                self.consecutive_errors = 0;
                Ok(())
            }
            Err(e) => {
                self.consecutive_errors += 1;
                tracing::debug!(error = %e, "CPU decode error");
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
    use crate::pipeline::tests::test_output;

    /// A lone P-slice NAL (type 1) with junk payload.
    const P_SLICE: [u8; 13] = [
        0, 0, 0, 1, 0x41, 0x9a, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80,
    ];

    /// A `w`x`h` YUV 4:2:0 frame, black left of `split` and white from it on.
    fn split_frame(w: i32, h: i32, split: i32) -> *mut ff::AVFrame {
        // SAFETY: allocates and fills a frame it owns; plane sizes follow from get_buffer.
        unsafe {
            let f = ff::av_frame_alloc();
            (*f).width = w;
            (*f).height = h;
            (*f).format = ff::AVPixelFormat::AV_PIX_FMT_YUV420P as c_int;
            assert!(ff::av_frame_get_buffer(f, 0) >= 0);
            for y in 0..h {
                let row = (*f).data[0].offset((y * (*f).linesize[0]) as isize);
                for x in 0..w {
                    *row.offset(x as isize) = if x < split { 16 } else { 235 };
                }
            }
            for p in 1..3 {
                for y in 0..h / 2 {
                    let row = (*f).data[p].offset((y * (*f).linesize[p]) as isize);
                    std::ptr::write_bytes(row, 128, (w / 2) as usize);
                }
            }
            f
        }
    }

    #[test]
    fn scale_crop_scales_only_the_crop_pixels() {
        let mut f = split_frame(64, 32, 32);
        let mut scaler = Scaler::default();
        let mut dst = vec![0u8; 16 * 8 * 4];
        for sharp in [false, true] {
            // The right half is white only.
            let crop = CropPx {
                x: 32,
                y: 0,
                w: 32,
                h: 32,
            };
            // SAFETY: f is a valid software frame.
            unsafe { scaler.scale_crop(f, &mut dst, 16, 8, crop, sharp) }.unwrap();
            assert!(
                dst.chunks(4).all(|p| p[0] > 230),
                "sharp={sharp}: right half is white"
            );
            // The left half is black only.
            let crop = CropPx {
                x: 0,
                y: 0,
                w: 32,
                h: 32,
            };
            // SAFETY: as above.
            unsafe { scaler.scale_crop(f, &mut dst, 16, 8, crop, sharp) }.unwrap();
            assert!(
                dst.chunks(4).all(|p| p[0] < 25),
                "sharp={sharp}: left half is black"
            );
        }
        // The whole frame holds both.
        // SAFETY: as above.
        unsafe { scaler.scale_crop(f, &mut dst, 16, 8, CropPx::full((64, 32)), false) }.unwrap();
        assert!(dst[0] < 25 && dst[15 * 4] > 230);
        // SAFETY: frees the frame allocated above.
        unsafe { ff::av_frame_free(&mut f) };
    }

    #[test]
    fn skips_non_key_units_before_the_first_keyframe() {
        let mut dec = CpuDecoder::open(Codec::H264).expect("open h264");
        let (shared, mut out_parts) = test_output();
        for _ in 0..3 {
            let au = AccessUnit {
                data: P_SLICE.to_vec(),
                is_key: false,
                w: 0,
                h: 0,
                pts_us: None,
            };
            let mut out = out_parts.output(&shared);
            dec.decode(&au, &mut out).expect("no fatal error");
        }
        assert_eq!(shared.frames(), 0);
        assert_eq!(dec.consecutive_errors, 0);
        assert_eq!(shared.skips(), 3);
    }

    #[test]
    fn packet_len_rejects_what_a_c_int_cannot_hold() {
        assert_eq!(packet_len(0), Ok(0));
        assert_eq!(packet_len(1 << 20), Ok(1 << 20));
        assert_eq!(packet_len(c_int::MAX as usize), Ok(c_int::MAX));
        assert!(packet_len(c_int::MAX as usize + 1).is_err());
        assert!(packet_len(usize::MAX).is_err());
    }

    #[test]
    fn qscale_mapping() {
        assert_eq!(jpeg_qscale(100), 2);
        assert_eq!(jpeg_qscale(90), 4);
        assert_eq!(jpeg_qscale(1), 30);
        assert_eq!(jpeg_qscale(0), 30);
    }

    /// CPU cost per frame of each tile path (ADR-0053), on the committed fixtures. Prints a
    /// table; run with `cargo test -p camdeck-media --release --lib zoom_paths_bench --
    /// --ignored --nocapture`.
    #[test]
    #[ignore = "bench: run by hand with --ignored --nocapture"]
    fn zoom_paths_bench() {
        use crate::recorder::tests::fixture_units;
        fn median(mut v: Vec<f64>) -> f64 {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        }
        for (name, tile) in [
            ("h264-720p.mp4", (960u32, 540u32)),
            ("hevc-1440p.mp4", (960u32, 540u32)),
            ("hevc-1440p.mp4", (1920u32, 1080u32)),
        ] {
            let (codec, aus) = fixture_units(name);
            let mut dec = Decoder::open(codec, CPU_THREADS, |_| Ok(())).unwrap();
            let mut scaler = Scaler::default();
            let mut dst = vec![0u8; (tile.0 * tile.1 * 4) as usize];
            let (mut t_dec, mut t_full, mut t_bil, mut t_lan) = (vec![], vec![], vec![], vec![]);
            for au in aus.iter().take(150) {
                let t = Instant::now();
                dec.send(&au.data).unwrap();
                loop {
                    match dec.receive().unwrap() {
                        Recv::Again | Recv::Eof => break,
                        Recv::Frame => {}
                    }
                    t_dec.push(t.elapsed().as_secs_f64() * 1e3);
                    let f = dec.frame();
                    // SAFETY: receive() returned Frame.
                    let (w, h) = unsafe { ((*f).width as u32, (*f).height as u32) };
                    // 2x zoom on the centre plus the 10% margin the UI asks for: 60% of the frame.
                    let crop = CropPx {
                        x: (w / 5) & !1,
                        y: (h / 5) & !1,
                        w: (w * 3 / 5) & !1,
                        h: (h * 3 / 5) & !1,
                    };
                    for (c, sharp, out) in [
                        (CropPx::full((w, h)), false, &mut t_full),
                        (crop, false, &mut t_bil),
                        (crop, true, &mut t_lan),
                    ] {
                        let t = Instant::now();
                        // SAFETY: `f` holds the decoded software frame.
                        unsafe { scaler.scale_crop(f, &mut dst, tile.0, tile.1, c, sharp) }
                            .unwrap();
                        out.push(t.elapsed().as_secs_f64() * 1e3);
                    }
                }
            }
            println!(
                "{name} -> {}x{}: decode {:.2} ms | scale full bilinear {:.2} | 2x crop bilinear {:.2} | 2x crop lanczos {:.2} (median ms/frame, {} frames)",
                tile.0,
                tile.1,
                median(t_dec),
                median(t_full),
                median(t_bil),
                median(t_lan.clone()),
                t_lan.len()
            );
        }
    }
}
