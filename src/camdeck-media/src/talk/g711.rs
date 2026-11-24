//! G.711 µ-law and A-law encoders (ITU-T G.711, the classic segment-search form).

/// Converts a float sample in [-1, 1] to 16-bit PCM, clamping.
pub fn to_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Encodes one 16-bit sample as µ-law.
pub fn mulaw(sample: i16) -> u8 {
    const BIAS: i32 = 0x84 >> 2;
    const CLIP: i32 = 8159;
    const SEG_END: [i32; 8] = [0x3F, 0x7F, 0xFF, 0x1FF, 0x3FF, 0x7FF, 0xFFF, 0x1FFF];
    let mut pcm = i32::from(sample) >> 2;
    let mask = if pcm < 0 {
        pcm = -pcm;
        0x7F
    } else {
        0xFF
    };
    let pcm = pcm.min(CLIP) + BIAS;
    match SEG_END.iter().position(|&end| pcm <= end) {
        None => 0x7F ^ mask,
        Some(seg) => (((seg as i32) << 4 | ((pcm >> (seg + 1)) & 0xF)) as u8) ^ mask,
    }
}

/// Encodes one 16-bit sample as A-law.
pub fn alaw(sample: i16) -> u8 {
    const SEG_END: [i32; 8] = [0x1F, 0x3F, 0x7F, 0xFF, 0x1FF, 0x3FF, 0x7FF, 0xFFF];
    let mut pcm = i32::from(sample) >> 3;
    let mask = if pcm >= 0 {
        0xD5
    } else {
        pcm = -pcm - 1;
        0x55
    };
    match SEG_END.iter().position(|&end| pcm <= end) {
        None => 0x7F ^ mask,
        Some(seg) => {
            let shift = if seg < 2 { 1 } else { seg };
            (((seg as i32) << 4 | ((pcm >> shift) & 0xF)) as u8) ^ mask
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::AudioCodec;
    use crate::audio::decode::AudioDecoder;

    #[test]
    fn mulaw_known_vectors() {
        assert_eq!(mulaw(0), 0xFF);
        assert_eq!(mulaw(-1), 0x7E);
        assert_eq!(mulaw(i16::MAX), 0x80);
        assert_eq!(mulaw(i16::MIN), 0x00);
        assert_eq!(mulaw(1000), 0xCE);
        assert_eq!(mulaw(-1000), 0x4E);
    }

    #[test]
    fn alaw_known_vectors() {
        assert_eq!(alaw(0), 0xD5);
        assert_eq!(alaw(-1), 0x55);
        assert_eq!(alaw(i16::MAX), 0xAA);
        assert_eq!(alaw(i16::MIN), 0x2A);
        assert_eq!(alaw(1000), 0xFA);
        assert_eq!(alaw(-1000), 0x7A);
    }

    #[test]
    fn float_conversion_clamps() {
        assert_eq!(to_i16(0.0), 0);
        assert_eq!(to_i16(2.0), i16::MAX);
        assert_eq!(to_i16(-2.0), -i16::MAX);
    }

    /// Encoding then decoding with FFmpeg's G.711 decoder stays within the codec's
    /// quantisation step (about 1/16 of the value for the largest segment).
    fn round_trip(codec: AudioCodec, enc: fn(i16) -> u8) {
        let input: Vec<i16> = (-32_000..32_000).step_by(250).collect();
        let bytes: Vec<u8> = input.iter().map(|&s| enc(s)).collect();
        let mut dec = AudioDecoder::open(codec).expect("decoder");
        let pcm = dec.decode(&bytes).expect("decode");
        assert_eq!(pcm.samples.len(), input.len());
        for (&want, &got) in input.iter().zip(&pcm.samples) {
            let want = f32::from(want) / 32768.0;
            let tol = want.abs() / 16.0 + 0.002;
            assert!((want - got).abs() <= tol, "want {want} got {got}");
        }
    }

    #[test]
    fn mulaw_round_trips_through_ffmpeg() {
        round_trip(AudioCodec::Mulaw, mulaw);
    }

    #[test]
    fn alaw_round_trips_through_ffmpeg() {
        round_trip(AudioCodec::Alaw, alaw);
    }
}
