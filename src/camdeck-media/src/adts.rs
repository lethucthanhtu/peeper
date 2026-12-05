//! ADTS header facts shared by the writer (`demux.rs` wraps raw AAC) and the readers
//! (`recorder.rs` reads the stream parameters, `audio/decode.rs` splits frames).

/// Header length without a CRC.
pub(crate) const HEADER_LEN: usize = 7;
/// First header byte: the high eight bits of the 12-bit sync word.
pub(crate) const SYNC_0: u8 = 0xFF;
/// Bits of the second header byte that belong to the sync word.
pub(crate) const SYNC_1_MASK: u8 = 0xF0;
/// Second header byte as written: sync, MPEG-4, layer 0, protection absent (no CRC).
pub(crate) const BYTE_1: u8 = 0xF1;
/// Sampling rates by the 4-bit frequency index; the indices after these are reserved.
pub(crate) const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

const _: () = assert!(BYTE_1 & SYNC_1_MASK == SYNC_1_MASK);
