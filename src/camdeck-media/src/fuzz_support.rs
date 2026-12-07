//! Entry points for the fuzz targets and the corpus tests, which cannot reach the crate's
//! private parsers. Not part of the supported API. Each takes raw bytes and returns nothing:
//! the only contract is that none of them panics or loops without bound.

use camdeck_core::caps::Codec;

use crate::demux::{adts_header, nal_units, sps_profile};
use crate::pipe_common::{Assembler, Record, read_record, sps_dims};

/// An Annex B access unit: NAL splitting, profile and picture-size probes, and the pipe
/// assembler (which scans for key frames and merges the stored parameter sets).
pub fn annex_b(data: &[u8]) {
    for codec in [Codec::H264, Codec::H265] {
        let _ = nal_units(data).count();
        let _ = sps_profile(codec, data);
        let _ = sps_dims(codec, data);
        let mut assembler = Assembler::default();
        assembler.config(data.to_vec());
        let _ = assembler.video(codec, 0, data.to_vec());
        let _ = assembler.video(codec, u64::MAX, data.to_vec());
    }
}

/// An AudioSpecificConfig plus a frame length: the ADTS header writer.
pub fn adts_config(asc: &[u8], len: usize) {
    let _ = adts_header(asc, len);
}

/// The length-prefixed record stream a bridge writes to the named pipe.
pub async fn pipe_records(mut data: &[u8]) {
    let mut assembler = Assembler::default();
    while let Ok(Some(record)) = read_record(&mut data).await {
        match record {
            Record::Video {
                codec,
                pts_us,
                data,
            } => {
                let _ = assembler.video(codec, pts_us, data);
            }
            Record::Config(config) => assembler.config(config),
            Record::Audio(_) | Record::Skipped => {}
            Record::End => break,
        }
    }
}

/// An ADTS byte stream: the frame splitter and the recorder's header and payload readers.
#[cfg(windows)]
pub fn adts_stream(data: &[u8]) {
    for frame in crate::audio::decode::adts_frames(data) {
        crate::recorder::exercise_adts_frame(frame);
    }
    crate::recorder::exercise_adts_frame(data);
}
