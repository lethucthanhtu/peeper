//! Demuxed units → §7.3 records. Video is held back until the first keyframe so the core's
//! decoder starts clean; a `Config` record carrying the parameter sets precedes it and is
//! re-sent whenever they change.

use std::io::{self, Write};

use crate::framing::{RecordType, write_record};
use crate::imkh::{AudioCodec, VideoCodec};
use crate::nal;
use crate::ps::{Unit, UnitKind};

#[derive(Debug, Default, Clone)]
pub struct Stats {
    pub aus: u64,
    pub keyframes: u64,
    pub audio_units: u64,
    pub video_bytes: u64,
    pub audio_bytes: u64,
    pub dropped_before_key: u64,
    pub codec: Option<VideoCodec>,
    pub audio_codec: Option<AudioCodec>,
    pub last_pts_us: u64,
}

pub struct AuSink<W: Write> {
    out: W,
    config: Option<Vec<u8>>,
    started: bool,
    pub stats: Stats,
}

impl<W: Write> AuSink<W> {
    pub fn new(out: W) -> Self {
        Self {
            out,
            config: None,
            started: false,
            stats: Stats::default(),
        }
    }

    /// Whether the first keyframe was written; audio before it is dropped.
    pub fn started(&self) -> bool {
        self.started
    }

    pub fn push(&mut self, u: &Unit) -> io::Result<()> {
        match u.kind {
            UnitKind::Video(codec) => self.video(codec, u),
            UnitKind::Audio(codec) => self.audio(codec, u),
        }
    }

    fn video(&mut self, codec: VideoCodec, u: &Unit) -> io::Result<()> {
        let ty = match codec {
            VideoCodec::H264 => RecordType::H264,
            VideoCodec::H265 => RecordType::H265,
            VideoCodec::Other(_) => return Ok(()),
        };
        let key = nal::split(&u.data)
            .iter()
            .any(|n| nal::is_keyframe(codec, n));
        if let Some(ps) = nal::param_sets(codec, &u.data)
            && self.config.as_deref() != Some(&ps[..])
        {
            write_record(&mut self.out, RecordType::Config, u.pts_us, &ps)?;
            self.config = Some(ps);
        }
        if !self.started {
            if !(key && self.config.is_some()) {
                self.stats.dropped_before_key += 1;
                return Ok(());
            }
            self.started = true;
        }
        write_record(&mut self.out, ty, u.pts_us, &u.data)?;
        let s = &mut self.stats;
        s.codec = Some(codec);
        s.aus += 1;
        s.keyframes += key as u64;
        s.video_bytes += u.data.len() as u64;
        s.last_pts_us = u.pts_us;
        Ok(())
    }

    fn audio(&mut self, codec: AudioCodec, u: &Unit) -> io::Result<()> {
        let ty = match codec {
            AudioCodec::Aac => RecordType::Aac,
            AudioCodec::Mulaw => RecordType::Mulaw,
            AudioCodec::Alaw => RecordType::Alaw,
            _ => return Ok(()),
        };
        if !self.started {
            return Ok(());
        }
        write_record(&mut self.out, ty, u.pts_us, &u.data)?;
        self.stats.audio_codec = Some(codec);
        self.stats.audio_units += 1;
        self.stats.audio_bytes += u.data.len() as u64;
        Ok(())
    }

    /// Sends the `End` record and flushes.
    pub fn finish(&mut self) -> io::Result<()> {
        write_record(&mut self.out, RecordType::End, self.stats.last_pts_us, &[])?;
        self.out.flush()
    }

    pub fn into_inner(self) -> W {
        self.out
    }
}

/// Opens the core-created pipe `\\.\pipe\camdeck-...` as a client, retrying while it is busy.
pub fn connect_pipe(name: &str, timeout: std::time::Duration) -> io::Result<std::fs::File> {
    if !name.starts_with(r"\\.\pipe\") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a local pipe name",
        ));
    }
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match std::fs::OpenOptions::new().write(true).open(name) {
            Ok(f) => return Ok(f),
            // 231 = ERROR_PIPE_BUSY, 2 = not created yet.
            Err(e)
                if matches!(e.raw_os_error(), Some(231 | 2))
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framing::read_record;

    fn h264(nals: &[&[u8]]) -> Vec<u8> {
        nals.iter()
            .flat_map(|n| [&[0, 0, 0, 1][..], n].concat())
            .collect()
    }

    fn unit(data: Vec<u8>, pts_us: u64) -> Unit {
        Unit {
            kind: UnitKind::Video(VideoCodec::H264),
            pts_us,
            data,
            wire_type: None,
        }
    }

    #[test]
    fn waits_for_keyframe_and_sends_config_first() {
        let mut s = AuSink::new(Vec::new());
        s.push(&unit(h264(&[&[0x41, 1, 2]]), 0)).unwrap(); // P slice before any IDR
        let sps: &[u8] = &[0x67, 0x42, 0, 0x1e];
        let pps: &[u8] = &[0x68, 0xce, 0x3c, 0x80];
        s.push(&unit(h264(&[sps, pps, &[0x65, 0x88, 0x84]]), 40_000))
            .unwrap();
        s.push(&unit(h264(&[&[0x41, 9]]), 80_000)).unwrap();
        s.push(&Unit {
            kind: UnitKind::Audio(AudioCodec::Alaw),
            pts_us: 81_000,
            data: vec![0xd5; 160],
            wire_type: None,
        })
        .unwrap();
        s.finish().unwrap();
        assert_eq!(s.stats.aus, 2);
        assert_eq!(s.stats.keyframes, 1);
        assert_eq!(s.stats.dropped_before_key, 1);
        let buf = s.into_inner();
        let mut r = &buf[..];
        let mut tys = vec![];
        while let Some(rec) = read_record(&mut r, 1 << 20).unwrap() {
            tys.push((rec.ty, rec.pts_us));
        }
        assert_eq!(
            tys,
            vec![
                (3, 40_000),
                (1, 40_000),
                (1, 80_000),
                (6, 81_000),
                (255, 80_000)
            ]
        );
    }

    #[test]
    fn rejects_non_pipe_names() {
        assert!(connect_pipe(r"C:\temp\x", std::time::Duration::ZERO).is_err());
    }
}
