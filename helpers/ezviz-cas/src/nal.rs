//! Annex B helpers: split NAL units, classify them, pull out parameter sets.

use crate::imkh::VideoCodec;

/// Iterates the NAL unit bodies (without start codes) of an Annex B buffer.
pub fn split(buf: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= buf.len() {
        if buf[i] == 0 && buf[i + 1] == 0 && buf[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::with_capacity(starts.len());
    for (k, &s) in starts.iter().enumerate() {
        let mut e = starts.get(k + 1).map_or(buf.len(), |&n| n - 3);
        // A 4-byte start code leaves one zero before the 3-byte code; trailing zeros are not NAL data.
        while e > s && buf[e - 1] == 0 {
            e -= 1;
        }
        if e > s {
            out.push(&buf[s..e]);
        }
    }
    out
}

fn nal_type(codec: VideoCodec, nal: &[u8]) -> u8 {
    match codec {
        VideoCodec::H265 => (nal[0] >> 1) & 0x3f,
        _ => nal[0] & 0x1f,
    }
}

/// True for VPS/SPS/PPS.
pub fn is_param_set(codec: VideoCodec, nal: &[u8]) -> bool {
    let t = nal_type(codec, nal);
    match codec {
        VideoCodec::H265 => (32..=34).contains(&t),
        _ => t == 7 || t == 8,
    }
}

/// True for an IDR/IRAP slice.
pub fn is_keyframe(codec: VideoCodec, nal: &[u8]) -> bool {
    let t = nal_type(codec, nal);
    match codec {
        VideoCodec::H265 => (16..=21).contains(&t),
        _ => t == 5,
    }
}

/// Parameter sets of `au` as an Annex B buffer (4-byte start codes), or `None` if there are none.
pub fn param_sets(codec: VideoCodec, au: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for n in split(au).into_iter().filter(|n| is_param_set(codec, n)) {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(n);
    }
    (!out.is_empty()).then_some(out)
}

/// Guesses the codec from the NAL headers when the container did not say.
pub fn sniff(au: &[u8]) -> Option<VideoCodec> {
    for n in split(au) {
        // H.265 header: forbidden bit 0, type 32..=34 for VPS/SPS/PPS, layer 0, tid 1.
        if n.len() >= 2
            && n[0] & 0x81 == 0
            && (32..=34).contains(&((n[0] >> 1) & 0x3f))
            && n[1] == 1
        {
            return Some(VideoCodec::H265);
        }
        if n[0] & 0x80 == 0 && matches!(n[0] & 0x1f, 7 | 8) {
            return Some(VideoCodec::H264);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const H264_AU: &[u8] = &[
        0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 9, 9,
    ];
    const H265_AU: &[u8] = &[
        0, 0, 0, 1, 0x40, 1, 7, 0, 0, 0, 1, 0x42, 1, 8, 0, 0, 0, 1, 0x44, 1, 9, 0, 0, 1, 0x26, 1, 5,
    ];

    #[test]
    fn splits_three_and_four_byte_start_codes() {
        let n = split(H264_AU);
        assert_eq!(
            n,
            vec![&[0x67, 1, 2][..], &[0x68, 3][..], &[0x65, 9, 9][..]]
        );
    }

    #[test]
    fn extracts_h264_param_sets_and_keyframe() {
        assert_eq!(
            param_sets(VideoCodec::H264, H264_AU).unwrap(),
            [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3]
        );
        assert!(
            split(H264_AU)
                .iter()
                .any(|n| is_keyframe(VideoCodec::H264, n))
        );
        assert!(param_sets(VideoCodec::H264, &[0, 0, 1, 0x41, 1]).is_none());
    }

    #[test]
    fn extracts_h265_vps_sps_pps_and_irap() {
        let ps = param_sets(VideoCodec::H265, H265_AU).unwrap();
        assert_eq!(split(&ps).len(), 3);
        assert!(
            split(H265_AU)
                .iter()
                .any(|n| is_keyframe(VideoCodec::H265, n))
        );
    }

    #[test]
    fn sniffs_codec() {
        assert_eq!(sniff(H264_AU), Some(VideoCodec::H264));
        assert_eq!(sniff(H265_AU), Some(VideoCodec::H265));
        assert_eq!(sniff(&[0, 0, 1, 0x41]), None);
    }
}
