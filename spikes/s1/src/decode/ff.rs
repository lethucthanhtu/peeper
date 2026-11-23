//! Thin unsafe wrappers over `ffmpeg-sys-next` (decoder context, packet/frame, swscale).
//! Ruling: `ffmpeg-next` was dropped (no FFmpeg 9 support), so the decode paths talk to the
//! sys crate through this module; it is one of the files where `unsafe` is allowed.
use anyhow::{Result, bail};
use ffmpeg_sys_next as ff;
use std::ffi::{c_char, c_int};
use std::ptr;
use std::sync::Once;

use crate::rtsp::Codec;

/// Quiets FFmpeg's logger once per process.
pub fn init() {
    static ONCE: Once = Once::new();
    // SAFETY: plain global setter with no preconditions.
    ONCE.call_once(|| unsafe { ff::av_log_set_level(ff::AV_LOG_ERROR) });
}

pub fn err_str(code: c_int) -> String {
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

pub enum Recv {
    Frame,
    Again,
    Eof,
}

/// An opened `AVCodecContext` plus one reusable packet and frame.
pub struct Decoder {
    ctx: *mut ff::AVCodecContext,
    pkt: *mut ff::AVPacket,
    frame: *mut ff::AVFrame,
}

// SAFETY: the context, packet and frame are owned exclusively by this value and only used
// from whichever single thread holds it.
unsafe impl Send for Decoder {}

impl Decoder {
    /// `configure` runs on the allocated context before `avcodec_open2` (hw device setup).
    pub fn open(
        codec: Codec,
        threads: u32,
        extradata: &[u8],
        configure: impl FnOnce(*mut ff::AVCodecContext) -> Result<()>,
    ) -> Result<Decoder> {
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
                bail!("FFmpeg has no {} decoder", codec.as_str());
            }
            let me = Decoder {
                ctx: ff::avcodec_alloc_context3(dec),
                pkt: ff::av_packet_alloc(),
                frame: ff::av_frame_alloc(),
            };
            if me.ctx.is_null() || me.pkt.is_null() || me.frame.is_null() {
                bail!("FFmpeg allocation failed");
            }
            (*me.ctx).thread_count = threads as c_int;
            // Frame threading adds a frame of latency and a frame-sized buffer per thread.
            (*me.ctx).thread_type = ff::FF_THREAD_SLICE as c_int;
            if !extradata.is_empty() {
                let n = extradata.len();
                let p = ff::av_malloc(n + ff::AV_INPUT_BUFFER_PADDING_SIZE as usize) as *mut u8;
                if p.is_null() {
                    bail!("FFmpeg allocation failed");
                }
                ptr::copy_nonoverlapping(extradata.as_ptr(), p, n);
                ptr::write_bytes(p.add(n), 0, ff::AV_INPUT_BUFFER_PADDING_SIZE as usize);
                (*me.ctx).extradata = p;
                (*me.ctx).extradata_size = n as c_int;
            }
            configure(me.ctx)?;
            let r = ff::avcodec_open2(me.ctx, dec, ptr::null_mut());
            if r < 0 {
                bail!("avcodec_open2: {}", err_str(r));
            }
            Ok(me)
        }
    }

    /// Sends one Annex B access unit.
    pub fn send(&mut self, data: &[u8]) -> Result<()> {
        // SAFETY: pkt is owned; av_new_packet allocates `len` bytes plus zeroed padding.
        unsafe {
            ff::av_packet_unref(self.pkt);
            let r = ff::av_new_packet(self.pkt, data.len() as c_int);
            if r < 0 {
                bail!("av_new_packet: {}", err_str(r));
            }
            ptr::copy_nonoverlapping(data.as_ptr(), (*self.pkt).data, data.len());
            let r = ff::avcodec_send_packet(self.ctx, self.pkt);
            ff::av_packet_unref(self.pkt);
            if r < 0 {
                bail!("avcodec_send_packet: {}", err_str(r));
            }
        }
        Ok(())
    }

    /// On `Recv::Frame` the decoded picture is in [`Decoder::frame`] until the next call.
    pub fn receive(&mut self) -> Result<Recv> {
        // SAFETY: ctx and frame are owned and valid.
        let r = unsafe {
            ff::av_frame_unref(self.frame);
            ff::avcodec_receive_frame(self.ctx, self.frame)
        };
        match r {
            0 => Ok(Recv::Frame),
            r if r == averror_eagain() => Ok(Recv::Again),
            r if r == ff::AVERROR_EOF => Ok(Recv::Eof),
            r => bail!("avcodec_receive_frame: {}", err_str(r)),
        }
    }

    pub fn frame(&self) -> *mut ff::AVFrame {
        self.frame
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the free functions accept pointers to null and null them out.
        unsafe {
            ff::av_frame_free(&mut self.frame);
            ff::av_packet_free(&mut self.pkt);
            ff::avcodec_free_context(&mut self.ctx);
        }
    }
}

/// A cached swscale context converting any decoded software frame to packed BGRA.
pub struct Scaler {
    ctx: *mut ff::SwsContext,
}

// SAFETY: owned exclusively, used from one thread at a time.
unsafe impl Send for Scaler {}

impl Default for Scaler {
    fn default() -> Self {
        Scaler {
            ctx: ptr::null_mut(),
        }
    }
}

impl Scaler {
    /// Scales `frame` (a software frame) into `dst`, packed BGRA `width`x`height`,
    /// stride `width * 4`.
    ///
    /// # Safety
    /// `frame` must point to a valid decoded software `AVFrame`.
    pub unsafe fn scale(
        &mut self,
        frame: *const ff::AVFrame,
        dst: &mut [u8],
        width: u32,
        height: u32,
    ) -> Result<()> {
        let stride = width as usize * 4;
        if dst.len() < stride * height as usize {
            bail!("destination buffer too small for {width}x{height} BGRA");
        }
        // SAFETY: caller guarantees frame; AVFrame.format is an AVPixelFormat value written
        // by FFmpeg itself; dst was length-checked above.
        unsafe {
            let f = &*frame;
            let src_fmt: ff::AVPixelFormat =
                std::mem::transmute::<c_int, ff::AVPixelFormat>(f.format);
            self.ctx = ff::sws_getCachedContext(
                self.ctx,
                f.width,
                f.height,
                src_fmt,
                width as c_int,
                height as c_int,
                ff::AVPixelFormat::AV_PIX_FMT_BGRA,
                ff::SwsFlags::SWS_BILINEAR as c_int,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            );
            if self.ctx.is_null() {
                bail!("sws_getCachedContext failed for format {}", f.format);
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
                bail!("sws_scale returned {h}");
            }
        }
        Ok(())
    }
}

impl Drop for Scaler {
    fn drop(&mut self) {
        // SAFETY: sws_freeContext accepts null.
        unsafe { ff::sws_freeContext(self.ctx) }
    }
}
