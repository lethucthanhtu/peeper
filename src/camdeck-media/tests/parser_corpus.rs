//! Stable-toolchain stand-in for `fuzz/fuzz_targets/fuzz_media.rs`: the Annex B, ADTS and
//! pipe-record parsers on hostile inputs plus a seeded pseudo-random loop. Nothing may
//! panic and a record never allocates past its announced limit.

#![allow(clippy::unwrap_used)]

use camdeck_media::fuzz_support::{adts_config, annex_b, pipe_records};

fn run_pipe(data: &[u8]) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    rt.block_on(pipe_records(data));
}

fn exercise(data: &[u8]) {
    annex_b(data);
    run_pipe(data);
    adts_config(data, data.len());
    adts_config(data, 0x1FFF);
    adts_config(data, usize::MAX - 7);
    #[cfg(windows)]
    camdeck_media::fuzz_support::adts_stream(data);
}

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// One pipe record: `len` (LE u32), type, timestamp, body.
fn record(ty: u8, pts: u64, body: &[u8]) -> Vec<u8> {
    let len = (body.len() + 9) as u32;
    let mut out = len.to_le_bytes().to_vec();
    out.push(ty);
    out.extend_from_slice(&pts.to_le_bytes());
    out.extend_from_slice(body);
    out
}

/// A hand-made H.264 SPS (profile 100) and PPS in Annex B form; fake, not from a device.
const H264_PARAMS: &[u8] = &[
    0, 0, 0, 1, 0x67, 100, 0, 0x1F, 0xAC, 0xD9, 0x40, 0x40, 0x04, 0, 0, 0, 1, 0x68, 0xEE, 0x3C,
    0x80,
];

fn corpus() -> Vec<Vec<u8>> {
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![0],
        vec![0, 0],
        vec![0, 0, 1],
        vec![0, 0, 0, 1],
        vec![0, 0, 1, 0, 0, 1],
        vec![0, 0, 1, 0x67],
        vec![0, 0, 1, 0x67, 100],
        vec![0, 0, 1, 0x40, 0x01],
        vec![0, 0, 1, 0x42, 0x01, 0x01],
        vec![0, 0, 1, 0x42, 0x01, 0x01, 0x01],
        vec![0xFF; 64],
        vec![0; 100_000],
        [vec![0u8; 100_000], vec![1]].concat(),
        [vec![0, 0, 1], vec![0x67; 1_000_000]].concat(),
        [vec![0, 0, 1, 0x67, 0x64, 0, 0x1F], vec![0xFF; 4096]].concat(),
        [vec![0, 0, 1, 0x67, 0x64, 0, 0x1F], vec![0; 4096]].concat(),
        [vec![0, 0, 1, 0x67, 0x64, 0, 0x1F], [0u8, 0, 3].repeat(4096)].concat(),
        H264_PARAMS.to_vec(),
        // ADTS frames: sync only, length field of zero, of 1, of the maximum, CRC bit both ways.
        vec![0xFF, 0xF1],
        vec![0xFF, 0xF1, 0x50, 0x80, 0x00, 0x1F, 0xFC],
        vec![0xFF, 0xF0, 0x50, 0x80, 0x01, 0x3F, 0xFC, 0, 0],
        vec![0xFF, 0xF1, 0x50, 0x83, 0xFF, 0xFF, 0xFC, 0],
        vec![0xFF, 0xF1, 0x7C, 0x00, 0x00, 0xFF, 0xFF],
        [vec![0xFF, 0xF1, 0x50, 0x80, 0x01, 0x1F, 0xFC], vec![0; 3]].concat(),
        // AudioSpecificConfigs: reserved rate index, channel 0 and 8, object 0 and 5.
        vec![0x12, 0x10],
        vec![0x17, 0x90],
        vec![0x00, 0x00],
        vec![0xFF, 0xFF],
        // Pipe records: lengths below the header, at the limit, above it, and a huge one.
        0u32.to_le_bytes().to_vec(),
        8u32.to_le_bytes().to_vec(),
        9u32.to_le_bytes().to_vec(),
        u32::MAX.to_le_bytes().to_vec(),
        (8u32 * 1024 * 1024 + 1).to_le_bytes().to_vec(),
        [(8u32 * 1024 * 1024).to_le_bytes().to_vec(), vec![1, 2, 3]].concat(),
        record(1, 0, &[]),
        record(1, u64::MAX, H264_PARAMS),
        record(2, 5, &[0, 0, 1, 0x40, 0x01, 1, 1]),
        record(3, 0, H264_PARAMS),
        record(3, 0, &[]),
        record(4, 0, &[0xFF, 0xF1]),
        record(5, 0, &[0; 160]),
        record(6, 0, &[0xFF; 160]),
        record(200, 0, b"future"),
        record(255, 0, &[]),
        [record(1, 0, H264_PARAMS), record(2, 0, H264_PARAMS)].concat(),
        [
            record(3, 0, H264_PARAMS),
            record(1, 1, &[0, 0, 1, 0x65, 0x88]),
            record(255, 0, &[]),
        ]
        .concat(),
    ];
    // Every truncated prefix of a small valid record stream.
    let stream = [
        record(3, 0, H264_PARAMS),
        record(1, 40_000, &[0, 0, 1, 0x65, 0x88, 0x84]),
        record(4, 40_000, &[0xFF, 0xF1, 0x50, 0x80, 0x01, 0x1F, 0xFC, 1]),
        record(255, 0, &[]),
    ]
    .concat();
    for end in 0..stream.len() {
        cases.push(stream[..end].to_vec());
    }
    cases
}

#[test]
fn fixed_hostile_inputs_do_not_panic() {
    for case in corpus() {
        exercise(&case);
    }
}

#[test]
fn seeded_random_bytes_do_not_panic() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..2_000 {
        let len = (xorshift(&mut state) % 512) as usize;
        let data: Vec<u8> = (0..len).map(|_| xorshift(&mut state) as u8).collect();
        exercise(&data);
    }
}

/// Random mutations of valid input get past the first rejection that noise hits, and the
/// byte values are biased towards the zeros and ones that drive the NAL and bit readers.
#[test]
fn seeded_mutations_of_valid_input_do_not_panic() {
    let seeds: [Vec<u8>; 3] = [
        H264_PARAMS.to_vec(),
        record(3, 0, H264_PARAMS),
        vec![0xFF, 0xF1, 0x50, 0x80, 0x01, 0x1F, 0xFC, 1],
    ];
    let mut state = 0xD1B5_4A32_D192_ED03u64;
    for _ in 0..3_000 {
        let mut data = seeds[(xorshift(&mut state) % seeds.len() as u64) as usize].clone();
        for _ in 0..(1 + xorshift(&mut state) % 6) {
            let at = (xorshift(&mut state) % data.len() as u64) as usize;
            let byte = match xorshift(&mut state) % 4 {
                0 => 0,
                1 => 1,
                2 => 0xFF,
                _ => xorshift(&mut state) as u8,
            };
            match xorshift(&mut state) % 3 {
                0 => data[at] = byte,
                1 => data.insert(at, byte),
                _ => {
                    data.remove(at);
                    if data.is_empty() {
                        data.push(0);
                    }
                }
            }
        }
        exercise(&data);
    }
}
