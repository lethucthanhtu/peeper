//! Says once per stream on stderr which audio a camera sends and why any of it is dropped, so
//! a camera without sound can be told apart from a camera whose sound is not supported.
//!
//! The lines hold fixed words, codec numbers and counts only: never an id, a key or a URL. The
//! bridge forwards exactly these forms to its log (`stream/audio_line.rs` in
//! `camdeck-bridge-ezviz`), so a new form must be added there too. The tests of both sides read the
//! forms from `audio_log/lines.txt`.

use std::fmt;

use crate::imkh::{AudioCodec, MediaHeader};

/// Why an audio unit did not reach the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropReason {
    /// Not AAC or G.711. Holds the IMKH codec, 0 when nothing names one.
    UnknownCodec(u16),
    /// Not AAC or G.711 and named by its PSM stream type only.
    StreamType(u8),
    /// An RTP payload type that is neither video nor G.711; it may be metadata.
    RtpPayload(u8),
    /// PS private stream 1, which the demuxer does not read; it may be metadata.
    PrivateStream,
    /// AAC before a readable parameter set showed whether the stream is encrypted, and how.
    AacUndecided,
    AacNoKey,
    AacWrongKey,
    /// The app only takes a stream from its first keyframe on.
    BeforeKeyframe,
}

impl DropReason {
    /// Holds a number from the stream, so a stream can make up many of them.
    fn is_numbered(self) -> bool {
        matches!(
            self,
            Self::UnknownCodec(_) | Self::StreamType(_) | Self::RtpPayload(_)
        )
    }
}

impl fmt::Display for DropReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCodec(id) => write!(f, "unknown codec 0x{id:04x}"),
            Self::StreamType(t) => write!(f, "unknown stream type 0x{t:02x}"),
            Self::RtpPayload(pt) => write!(f, "rtp payload type {pt} (may not be audio)"),
            Self::PrivateStream => f.write_str("private stream 0xbd (may not be audio)"),
            Self::AacUndecided => f.write_str("aac before encryption is known"),
            Self::AacNoKey => f.write_str("aac encrypted, no key"),
            Self::AacWrongKey => f.write_str("aac encrypted, wrong key"),
            Self::BeforeKeyframe => f.write_str("before first keyframe"),
        }
    }
}

/// Distinct numbered reasons kept per stream: a hostile stream could name every payload type.
const MAX_NUMBERED: usize = 8;

/// Codec lines per stream; a second one means the camera changed its audio format.
const MAX_CODEC_LINES: u8 = 4;

/// A reason that reaches this count is reported again: closing a view kills the helper, so
/// the totals printed at the end are often lost.
const REPORT_AT: u64 = 1000;

pub struct AudioLog {
    print: Box<dyn FnMut(&str)>,
    codec: Option<(AudioCodec, Option<u8>)>,
    codec_lines: u8,
    sent: u64,
    drops: Vec<(DropReason, u64)>,
}

impl AudioLog {
    /// A log printing to stderr, which the bridge reads.
    pub fn stderr() -> Self {
        Self::new(Box::new(|line| eprintln!("[ezviz-cas] {line}")))
    }

    pub fn new(print: Box<dyn FnMut(&str)>) -> Self {
        Self {
            print,
            codec: None,
            codec_lines: 0,
            sent: 0,
            drops: Vec::new(),
        }
    }

    /// The container (`ps` or `rtp`) was recognised; called once per stream.
    pub fn container(&mut self, name: &'static str, header: Option<&MediaHeader>) {
        match header {
            Some(h) => {
                let id = h.audio.imkh_id();
                (self.print)(&format!("audio container {name}, imkh 0x{id:04x}"));
            }
            None => (self.print)(&format!("audio container {name}, no imkh")),
        }
    }

    /// An audio unit of `codec` was read. `wire_type` is its PSM stream type (PS) or payload
    /// type (RTP), if the stream names one.
    pub fn seen(&mut self, codec: AudioCodec, wire_type: Option<u8>) {
        if self.codec == Some((codec, wire_type)) {
            return;
        }
        self.codec = Some((codec, wire_type));
        if self.codec_lines == MAX_CODEC_LINES {
            return;
        }
        self.codec_lines += 1;
        let name = match codec {
            AudioCodec::Aac => "aac",
            AudioCodec::Mulaw => "mulaw",
            AudioCodec::Alaw => "alaw",
            AudioCodec::None | AudioCodec::Other(_) => "unknown",
        };
        match wire_type {
            Some(t) => (self.print)(&format!("audio codec {name}, type 0x{t:02x}")),
            None => (self.print)(&format!("audio codec {name}, no type")),
        }
    }

    pub fn sent(&mut self) {
        self.sent += 1;
    }

    /// `n` units were dropped for `reason`.
    pub fn dropped(&mut self, reason: DropReason, n: u64) {
        if n == 0 {
            return;
        }
        let Some(i) = self.drops.iter().position(|(r, _)| *r == reason) else {
            let numbered = self.drops.iter().filter(|(r, _)| r.is_numbered()).count();
            if !reason.is_numbered() || numbered < MAX_NUMBERED {
                self.drops.push((reason, n));
                (self.print)(&format!("audio dropped: {reason}"));
            }
            return;
        };
        let count = &mut self.drops[i].1;
        let before = *count;
        *count += n;
        if before < REPORT_AT && *count >= REPORT_AT {
            let line = total_line(reason, *count);
            (self.print)(&line);
        }
    }
}

fn total_line(reason: DropReason, count: u64) -> String {
    format!("audio dropped {count} in total: {reason}")
}

/// The totals are printed however the stream ended.
impl Drop for AudioLog {
    fn drop(&mut self) {
        if self.sent > 0 {
            (self.print)(&format!("audio sent {} in total", self.sent));
        }
        for (reason, count) in std::mem::take(&mut self.drops) {
            (self.print)(&total_line(reason, count));
        }
    }
}

#[cfg(test)]
mod tests;
