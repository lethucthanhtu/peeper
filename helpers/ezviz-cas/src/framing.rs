//! Pipe record framing from bridge-protocol §7.3:
//! `[u32 len LE][u8 type][u64 pts_us LE][payload]`, where `len` counts type + pts + payload.

use std::io::{self, Read, Write};

/// Record type byte (bridge-protocol §7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RecordType {
    H264 = 1,
    H265 = 2,
    Config = 3,
    Aac = 4,
    Mulaw = 5,
    Alaw = 6,
    End = 255,
}

impl RecordType {
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            1 => Self::H264,
            2 => Self::H265,
            3 => Self::Config,
            4 => Self::Aac,
            5 => Self::Mulaw,
            6 => Self::Alaw,
            255 => Self::End,
            _ => return None,
        })
    }
}

/// Bytes of `type` + `pts_us` that `len` covers on top of the payload.
pub const RECORD_OVERHEAD: usize = 1 + 8;

/// Writes one record. Fails with `InvalidInput` when the payload cannot fit a u32 length.
pub fn write_record<W: Write>(
    w: &mut W,
    ty: RecordType,
    pts_us: u64,
    payload: &[u8],
) -> io::Result<()> {
    let len = u32::try_from(payload.len() + RECORD_OVERHEAD)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "record too large"))?;
    let mut head = [0u8; 4 + RECORD_OVERHEAD];
    head[..4].copy_from_slice(&len.to_le_bytes());
    head[4] = ty as u8;
    head[5..].copy_from_slice(&pts_us.to_le_bytes());
    w.write_all(&head)?;
    w.write_all(payload)
}

/// One decoded record (used by tests and by the owner-run tool to count what it got).
#[derive(Debug, PartialEq, Eq)]
pub struct Record {
    pub ty: u8,
    pub pts_us: u64,
    pub payload: Vec<u8>,
}

/// Reads one record; `Ok(None)` on a clean EOF before the length field.
pub fn read_record<R: Read>(r: &mut R, max_len: u32) -> io::Result<Option<Record>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len);
    if (len as usize) < RECORD_OVERHEAD || len > max_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bad record length",
        ));
    }
    let mut head = [0u8; RECORD_OVERHEAD];
    r.read_exact(&mut head)?;
    let mut payload = vec![0u8; len as usize - RECORD_OVERHEAD];
    r.read_exact(&mut payload)?;
    let mut pts = [0u8; 8];
    pts.copy_from_slice(&head[1..]);
    Ok(Some(Record {
        ty: head[0],
        pts_us: u64::from_le_bytes(pts),
        payload,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_layout_matches_spec() {
        let mut out = Vec::new();
        write_record(&mut out, RecordType::H265, 0x0102_0304_0506_0708, b"abc").unwrap();
        assert_eq!(
            out,
            [12, 0, 0, 0, 2, 8, 7, 6, 5, 4, 3, 2, 1, b'a', b'b', b'c'],
            "len = 1 + 8 + 3, type, pts LE, payload"
        );
    }

    #[test]
    fn end_record_has_empty_payload() {
        let mut out = Vec::new();
        write_record(&mut out, RecordType::End, 0, &[]).unwrap();
        assert_eq!(out.len(), 13);
        assert_eq!(&out[..5], &[9, 0, 0, 0, 255]);
    }

    #[test]
    fn roundtrip_and_clean_eof() {
        let mut out = Vec::new();
        write_record(&mut out, RecordType::H264, 40_000, &[0, 0, 0, 1, 0x65]).unwrap();
        write_record(&mut out, RecordType::Alaw, 41_000, &[0xd5; 160]).unwrap();
        let mut r = &out[..];
        let a = read_record(&mut r, 1 << 24).unwrap().unwrap();
        assert_eq!((a.ty, a.pts_us, a.payload.len()), (1, 40_000, 5));
        let b = read_record(&mut r, 1 << 24).unwrap().unwrap();
        assert_eq!((b.ty, b.pts_us, b.payload.len()), (6, 41_000, 160));
        assert!(read_record(&mut r, 1 << 24).unwrap().is_none());
    }

    #[test]
    fn rejects_short_and_oversized_lengths() {
        let short = [8u8, 0, 0, 0];
        assert!(read_record(&mut &short[..], 1 << 24).is_err());
        let big = [0xffu8, 0xff, 0xff, 0x7f];
        assert!(read_record(&mut &big[..], 1 << 24).is_err());
    }

    #[test]
    fn type_byte_roundtrip() {
        for t in [1u8, 2, 3, 4, 5, 6, 255] {
            assert_eq!(RecordType::from_u8(t).unwrap() as u8, t);
        }
        assert!(RecordType::from_u8(7).is_none());
    }
}
