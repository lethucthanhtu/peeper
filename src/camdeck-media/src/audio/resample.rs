//! Channel mapping and a streaming linear resampler (ADR-0015).
//!
//! Camera audio is 8 or 16 kHz speech; linear interpolation to the 44.1/48 kHz mix rate is
//! inaudible next to the codec's own band limit and needs no extra library.

/// Maps interleaved `from`-channel audio to `to` channels: mono is copied to every output
/// channel, anything wider keeps its first channels (missing ones are silent), and a mono
/// output takes the average.
pub fn map_channels(samples: &[f32], from: u16, to: u16) -> Vec<f32> {
    let (from, to) = (usize::from(from.max(1)), usize::from(to.max(1)));
    if from == to {
        return samples.to_vec();
    }
    let frames = samples.len() / from;
    let mut out = Vec::with_capacity(frames * to);
    for f in samples.chunks_exact(from) {
        if to == 1 {
            out.push(f.iter().sum::<f32>() / from as f32);
        } else if from == 1 {
            out.extend(std::iter::repeat_n(f[0], to));
        } else {
            out.extend((0..to).map(|c| f.get(c).copied().unwrap_or(0.0)));
        }
    }
    out
}

/// A streaming linear resampler for interleaved audio with a fixed channel count.
#[derive(Debug)]
pub struct Resampler {
    channels: usize,
    /// Position of the next output frame, in input frames relative to the current chunk;
    /// `prev` sits at -1.0.
    pos: f64,
    prev: Vec<f32>,
    /// The rates of the last chunk; a change restarts the stream.
    rates: (u32, u32),
}

impl Resampler {
    pub fn new(channels: u16) -> Resampler {
        let channels = usize::from(channels.max(1));
        Resampler {
            channels,
            pos: 0.0,
            prev: vec![0.0; channels],
            rates: (0, 0),
        }
    }

    /// Resamples `input` (at `from` Hz) to `to` Hz, appending to `out`.
    pub fn process(&mut self, input: &[f32], from: u32, to: u32, out: &mut Vec<f32>) {
        let ch = self.channels;
        let frames = input.len() / ch;
        if frames == 0 || from == 0 || to == 0 {
            return;
        }
        if (from, to) != self.rates {
            self.rates = (from, to);
            self.pos = 0.0;
            self.prev.copy_from_slice(&input[..ch]);
        }
        if from == to {
            out.extend_from_slice(&input[..frames * ch]);
            self.prev
                .copy_from_slice(&input[(frames - 1) * ch..frames * ch]);
            return;
        }
        let step = f64::from(from) / f64::from(to);
        let at = |i: isize, c: usize| -> f32 {
            if i < 0 {
                self.prev[c]
            } else {
                input[i as usize * ch + c]
            }
        };
        // Output frame at position p interpolates input frames floor(p) and floor(p)+1,
        // where frame -1 is the previous chunk's last frame.
        let last = (frames - 1) as isize;
        let mut p = self.pos;
        while p <= (frames - 1) as f64 {
            let i = p.floor() as isize;
            let t = (p - i as f64) as f32;
            for c in 0..ch {
                let a = at(i, c);
                let b = if i < last { at(i + 1, c) } else { a };
                out.push(a + (b - a) * t);
            }
            p += step;
        }
        self.pos = p - frames as f64;
        self.prev
            .copy_from_slice(&input[(frames - 1) * ch..frames * ch]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_map_up_down_and_across() {
        assert_eq!(map_channels(&[0.5, -0.5], 1, 2), vec![0.5, 0.5, -0.5, -0.5]);
        assert_eq!(map_channels(&[0.25, 0.75, 0.5, 1.0], 2, 1), vec![0.5, 0.75]);
        assert_eq!(map_channels(&[0.1, 0.2], 2, 4), vec![0.1, 0.2, 0.0, 0.0]);
        assert_eq!(map_channels(&[0.1, 0.2, 0.3], 3, 2), vec![0.1, 0.2]);
        assert_eq!(map_channels(&[0.1, 0.2], 2, 2), vec![0.1, 0.2]);
    }

    #[test]
    fn upsampling_keeps_length_and_level_across_chunks() {
        let mut r = Resampler::new(1);
        let mut out = Vec::new();
        // 1 s of a constant at 8 kHz in 20 ms chunks -> 1 s at 48 kHz.
        for _ in 0..50 {
            r.process(&[0.25; 160], 8000, 48_000, &mut out);
        }
        assert!((out.len() as i64 - 48_000).abs() <= 6, "{}", out.len());
        assert!(out.iter().all(|s| (s - 0.25).abs() < 1e-6));
    }

    #[test]
    fn upsampling_interpolates_a_ramp_without_seams() {
        let mut r = Resampler::new(1);
        let mut out = Vec::new();
        let ramp: Vec<f32> = (0..40).map(|i| i as f32).collect();
        r.process(&ramp[..20], 8000, 16_000, &mut out);
        r.process(&ramp[20..], 8000, 16_000, &mut out);
        // Every output is half an input step apart, including across the chunk seam.
        for w in out.windows(2) {
            assert!((w[1] - w[0] - 0.5).abs() < 1e-4, "{w:?}");
        }
        assert_eq!(out[0], 0.0);
    }

    #[test]
    fn downsampling_and_stereo() {
        let mut r = Resampler::new(2);
        let mut out = Vec::new();
        let input: Vec<f32> = (0..4800).flat_map(|_| [0.1, -0.1]).collect();
        r.process(&input, 48_000, 16_000, &mut out);
        assert!((out.len() as i64 - 3200).abs() <= 4, "{}", out.len());
        assert!(out.chunks(2).all(|f| f == [0.1, -0.1]));
    }

    #[test]
    fn same_rate_passes_through() {
        let mut r = Resampler::new(1);
        let mut out = Vec::new();
        r.process(&[0.1, 0.2, 0.3], 48_000, 48_000, &mut out);
        assert_eq!(out, vec![0.1, 0.2, 0.3]);
    }
}
