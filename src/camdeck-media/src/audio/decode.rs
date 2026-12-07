//! FFmpeg audio decode to interleaved `f32` PCM (ADR-0015).
//!
//! AAC arrives as ADTS frames, which carry their own configuration, so the decoder needs no
//! extradata. G.711 has no header at all: the context is set to 8 kHz mono before opening.

use std::ffi::c_int;
use std::ptr;

use ffmpeg_sys_next as ff;

use super::AudioCodec;
use crate::adts;
use crate::pipeline::decode_cpu::{err_str, init, packet_len};

/// Decoded audio: interleaved samples in -1.0..=1.0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pcm {
    pub samples: Vec<f32>,
    pub channels: u16,
    pub rate: u32,
}

/// An opened FFmpeg audio decoder.
pub struct AudioDecoder {
    ctx: *mut ff::AVCodecContext,
    pkt: *mut ff::AVPacket,
    frame: *mut ff::AVFrame,
}

// SAFETY: the context, packet and frame are owned exclusively by this value and only used
// from whichever single thread holds it.
unsafe impl Send for AudioDecoder {}

impl AudioDecoder {
    pub fn open(codec: AudioCodec) -> Result<AudioDecoder, String> {
        init();
        let id = match codec {
            AudioCodec::Aac => ff::AVCodecID::AV_CODEC_ID_AAC,
            AudioCodec::Mulaw => ff::AVCodecID::AV_CODEC_ID_PCM_MULAW,
            AudioCodec::Alaw => ff::AVCodecID::AV_CODEC_ID_PCM_ALAW,
        };
        // SAFETY: standard FFmpeg allocation sequence; every pointer is checked before use,
        // and a partially built decoder frees what it holds in Drop.
        unsafe {
            let dec = ff::avcodec_find_decoder(id);
            if dec.is_null() {
                return Err(format!("FFmpeg has no {codec:?} decoder"));
            }
            let me = AudioDecoder {
                ctx: ff::avcodec_alloc_context3(dec),
                pkt: ff::av_packet_alloc(),
                frame: ff::av_frame_alloc(),
            };
            if me.ctx.is_null() || me.pkt.is_null() || me.frame.is_null() {
                return Err("FFmpeg allocation failed".into());
            }
            if codec != AudioCodec::Aac {
                (*me.ctx).sample_rate = 8000;
                ff::av_channel_layout_default(&mut (*me.ctx).ch_layout, 1);
            }
            let r = ff::avcodec_open2(me.ctx, dec, ptr::null_mut());
            if r < 0 {
                return Err(format!("avcodec_open2: {}", err_str(r)));
            }
            Ok(me)
        }
    }

    /// Decodes one packet into all the PCM it yields (possibly none).
    pub fn decode(&mut self, data: &[u8]) -> Result<Pcm, String> {
        let mut out = Pcm::default();
        if data.is_empty() {
            return Ok(out);
        }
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
        loop {
            // SAFETY: ctx and frame are owned and valid.
            let r = unsafe {
                ff::av_frame_unref(self.frame);
                ff::avcodec_receive_frame(self.ctx, self.frame)
            };
            if r == -ff::EAGAIN || r == ff::AVERROR_EOF {
                return Ok(out);
            }
            if r < 0 {
                return Err(format!("avcodec_receive_frame: {}", err_str(r)));
            }
            // SAFETY: the frame holds decoded audio until the next unref.
            unsafe { self.append(&mut out)? };
        }
    }

    /// Appends the current frame to `out` as interleaved `f32`.
    ///
    /// # Safety
    /// `self.frame` must hold a decoded audio frame.
    unsafe fn append(&self, out: &mut Pcm) -> Result<(), String> {
        use ff::AVSampleFormat as F;
        // SAFETY: per the contract, the frame is a valid decoded audio frame.
        let f = unsafe { &*self.frame };
        let channels = usize::try_from(f.ch_layout.nb_channels).unwrap_or(0);
        let frames = usize::try_from(f.nb_samples).unwrap_or(0);
        if channels == 0 || frames == 0 {
            return Ok(());
        }
        let rate = u32::try_from(f.sample_rate).unwrap_or(0);
        let ch16 = u16::try_from(channels).map_err(|_| "too many channels".to_owned())?;
        if !out.samples.is_empty() && (out.channels != ch16 || out.rate != rate) {
            // A format change mid-packet: keep the first format only.
            return Ok(());
        }
        out.channels = ch16;
        out.rate = rate;
        let fmt = f.format;
        let is = |x: F| fmt == x as c_int;
        let planar = is(F::AV_SAMPLE_FMT_S16P)
            || is(F::AV_SAMPLE_FMT_FLTP)
            || is(F::AV_SAMPLE_FMT_S32P)
            || is(F::AV_SAMPLE_FMT_U8P)
            || is(F::AV_SAMPLE_FMT_DBLP);
        let width = if is(F::AV_SAMPLE_FMT_U8) || is(F::AV_SAMPLE_FMT_U8P) {
            1
        } else if is(F::AV_SAMPLE_FMT_S16) || is(F::AV_SAMPLE_FMT_S16P) {
            2
        } else if is(F::AV_SAMPLE_FMT_S32)
            || is(F::AV_SAMPLE_FMT_S32P)
            || is(F::AV_SAMPLE_FMT_FLT)
            || is(F::AV_SAMPLE_FMT_FLTP)
        {
            4
        } else if is(F::AV_SAMPLE_FMT_DBL) || is(F::AV_SAMPLE_FMT_DBLP) {
            8
        } else {
            return Err(format!("unsupported sample format {fmt}"));
        };
        let float = is(F::AV_SAMPLE_FMT_FLT) || is(F::AV_SAMPLE_FMT_FLTP);
        let double = is(F::AV_SAMPLE_FMT_DBL) || is(F::AV_SAMPLE_FMT_DBLP);
        let convert = |b: &[u8]| -> f32 {
            match width {
                1 => (f32::from(b[0]) - 128.0) / 128.0,
                2 => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0,
                4 if float => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                4 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
                _ if double => {
                    let mut a = [0u8; 8];
                    a.copy_from_slice(&b[..8]);
                    f64::from_le_bytes(a) as f32
                }
                _ => 0.0,
            }
        };
        out.samples.reserve(frames * channels);
        if planar {
            let mut planes = Vec::with_capacity(channels);
            for c in 0..channels {
                // SAFETY: a planar frame has one plane of `frames * width` bytes per channel,
                // reachable through extended_data.
                let p = unsafe { *f.extended_data.add(c) };
                if p.is_null() {
                    return Err("missing audio plane".into());
                }
                // SAFETY: see above.
                planes.push(unsafe { std::slice::from_raw_parts(p, frames * width) });
            }
            for i in 0..frames {
                for plane in &planes {
                    out.samples
                        .push(convert(&plane[i * width..(i + 1) * width]).clamp(-1.0, 1.0));
                }
            }
        } else {
            let p = f.data[0];
            if p.is_null() {
                return Err("missing audio data".into());
            }
            // SAFETY: a packed frame holds `frames * channels` samples in data[0].
            let all = unsafe { std::slice::from_raw_parts(p, frames * channels * width) };
            out.samples
                .extend(all.chunks_exact(width).map(|b| convert(b).clamp(-1.0, 1.0)));
        }
        Ok(())
    }
}

impl Drop for AudioDecoder {
    fn drop(&mut self) {
        // SAFETY: each pointer is either null or owned by this value; the free functions
        // accept a pointer to a null pointer.
        unsafe {
            ff::av_frame_free(&mut self.frame);
            ff::av_packet_free(&mut self.pkt);
            ff::avcodec_free_context(&mut self.ctx);
        }
    }
}

/// Splits an ADTS stream into frames (the header's 13-bit frame length).
pub fn adts_frames(mut data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    while data.len() >= adts::HEADER_LEN
        && data[0] == adts::SYNC_0
        && data[1] & adts::SYNC_1_MASK == adts::SYNC_1_MASK
    {
        let len = (usize::from(data[3] & 0x03) << 11)
            | (usize::from(data[4]) << 3)
            | (usize::from(data[5]) >> 5);
        if len < adts::HEADER_LEN || len > data.len() {
            break;
        }
        out.push(&data[..len]);
        data = &data[len..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/media/");

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{FIXTURES}{name}")).expect("fixture")
    }

    /// The fixtures are a 440 Hz sine: count rising zero crossings per second.
    fn crossings_per_second(pcm: &Pcm) -> f64 {
        let mono: Vec<f32> = pcm
            .samples
            .chunks(usize::from(pcm.channels))
            .map(|c| c[0])
            .collect();
        let n = mono
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        n as f64 * f64::from(pcm.rate) / mono.len() as f64
    }

    fn peak(pcm: &Pcm) -> f32 {
        pcm.samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }

    fn decode_g711(codec: AudioCodec, name: &str) {
        let data = fixture(name);
        let mut dec = AudioDecoder::open(codec).unwrap();
        let mut all = Pcm::default();
        // 20 ms packets, as RTP carries them.
        for chunk in data.chunks(160) {
            let pcm = dec.decode(chunk).unwrap();
            assert_eq!((pcm.channels, pcm.rate), (1, 8000));
            all.channels = pcm.channels;
            all.rate = pcm.rate;
            all.samples.extend(pcm.samples);
        }
        assert_eq!(all.samples.len(), 8000);
        let hz = crossings_per_second(&all);
        assert!((hz - 440.0).abs() < 10.0, "{hz} Hz");
        assert!(peak(&all) > 0.05, "silent: {}", peak(&all));
    }

    #[test]
    fn g711_mulaw_fixture_decodes_to_pcm() {
        decode_g711(AudioCodec::Mulaw, "tone-8k.ulaw");
    }

    #[test]
    fn g711_alaw_fixture_decodes_to_pcm() {
        decode_g711(AudioCodec::Alaw, "tone-8k.alaw");
    }

    #[test]
    fn aac_adts_fixture_decodes_to_pcm() {
        let data = fixture("tone-16k-mono.aac");
        let frames = adts_frames(&data);
        assert!(frames.len() >= 15, "{} ADTS frames", frames.len());
        assert_eq!(frames.iter().map(|f| f.len()).sum::<usize>(), data.len());
        let mut dec = AudioDecoder::open(AudioCodec::Aac).unwrap();
        let mut all = Pcm::default();
        for f in frames {
            let pcm = dec.decode(f).unwrap();
            if pcm.samples.is_empty() {
                continue;
            }
            assert_eq!((pcm.channels, pcm.rate), (1, 16_000));
            all.channels = pcm.channels;
            all.rate = pcm.rate;
            all.samples.extend(pcm.samples);
        }
        assert!(all.samples.len() >= 15_000, "{} samples", all.samples.len());
        let hz = crossings_per_second(&all);
        assert!((hz - 440.0).abs() < 15.0, "{hz} Hz");
        assert!(peak(&all) > 0.05);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        let mut dec = AudioDecoder::open(AudioCodec::Aac).unwrap();
        let _ = dec.decode(&[0xFF, 0xF1, 0, 0, 0, 0, 0, 1, 2, 3]);
        assert!(dec.decode(&[]).unwrap().samples.is_empty());
    }
}
