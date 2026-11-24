//! Finds the ONVIF backchannel in a DESCRIBE answer (ONVIF Streaming Specification 5.3).
//!
//! A camera that supports talk adds an audio media description marked `a=sendonly` (the
//! client sends, the camera plays) when the DESCRIBE carries
//! `Require: www.onvif.org/ver20/backchannel`. Retina sends with the first format of that
//! description, so only the first format decides whether CamDeck can talk; the others are
//! listed for the diagnostic.

use super::TalkCodec;

/// One RTP format offered on a backchannel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    pub payload_type: u8,
    /// Upper case, as written in `a=rtpmap` (`PCMU`, `PCMA`, `MPEG4-GENERIC`, ...).
    pub encoding: String,
    pub clock_rate: u32,
    pub channels: u16,
}

impl Format {
    /// The encoder for this format, if CamDeck has one.
    pub fn codec(&self) -> Option<TalkCodec> {
        TalkCodec::from_rtpmap(&self.encoding, self.clock_rate, self.channels)
    }
}

/// An `a=sendonly` audio media description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backchannel {
    /// Index among all media descriptions, which is retina's stream index.
    pub media_index: usize,
    pub formats: Vec<Format>,
}

impl Backchannel {
    /// The encoder for the first format, the one the camera expects.
    pub fn codec(&self) -> Option<TalkCodec> {
        self.formats.first().and_then(Format::codec)
    }
}

/// Every backchannel in `sdp`, in order.
pub fn backchannels(sdp: &str) -> Vec<Backchannel> {
    let mut session_dir: Option<&str> = None;
    let mut sections: Vec<Section> = Vec::new();
    for line in sdp.lines().map(str::trim) {
        if let Some(m) = line.strip_prefix("m=") {
            sections.push(Section::parse(m));
            continue;
        }
        let Some(attr) = line.strip_prefix("a=") else {
            continue;
        };
        let dir = matches!(attr, "sendonly" | "recvonly" | "sendrecv" | "inactive");
        match sections.last_mut() {
            None if dir => session_dir = Some(attr),
            None => {}
            Some(s) if dir => s.direction = Some(attr.to_owned()),
            Some(s) => {
                if let Some(map) = attr.strip_prefix("rtpmap:") {
                    s.rtpmap(map);
                }
            }
        }
    }
    sections
        .into_iter()
        .enumerate()
        .filter(|(_, s)| {
            s.media == "audio" && s.direction.as_deref().or(session_dir) == Some("sendonly")
        })
        .map(|(media_index, s)| Backchannel {
            media_index,
            formats: s.formats,
        })
        .collect()
}

#[derive(Debug)]
struct Section {
    media: String,
    direction: Option<String>,
    formats: Vec<Format>,
}

impl Section {
    /// `audio 0 RTP/AVP 0 8`.
    fn parse(m: &str) -> Section {
        let mut it = m.split_whitespace();
        let media = it.next().unwrap_or_default().to_owned();
        let formats = it
            .skip(2)
            .filter_map(|pt| pt.parse::<u8>().ok())
            .map(static_format)
            .collect();
        Section {
            media,
            direction: None,
            formats,
        }
    }

    /// `0 PCMU/8000[/1]`.
    fn rtpmap(&mut self, map: &str) {
        let Some((pt, rest)) = map.split_once(' ') else {
            return;
        };
        let Ok(pt) = pt.trim().parse::<u8>() else {
            return;
        };
        let Some(f) = self.formats.iter_mut().find(|f| f.payload_type == pt) else {
            return;
        };
        let mut parts = rest.trim().split('/');
        f.encoding = parts.next().unwrap_or_default().to_ascii_uppercase();
        f.clock_rate = parts.next().and_then(|r| r.parse().ok()).unwrap_or(0);
        f.channels = parts.next().and_then(|c| c.parse().ok()).unwrap_or(1);
    }
}

/// The RFC 3551 static payload types that matter for talk; others need an `a=rtpmap`.
fn static_format(payload_type: u8) -> Format {
    let (encoding, clock_rate) = match payload_type {
        0 => ("PCMU", 8000),
        8 => ("PCMA", 8000),
        _ => ("", 0),
    };
    Format {
        payload_type,
        encoding: encoding.to_owned(),
        clock_rate,
        channels: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "v=0\r\no=- 1 1 IN IP4 192.0.2.10\r\ns=Media\r\nt=0 0\r\n\
        a=control:*\r\n\
        m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=control:trackID=1\r\n\
        m=audio 0 RTP/AVP 0\r\na=rtpmap:0 PCMU/8000\r\na=control:trackID=2\r\n";

    fn sdp(back: &str) -> String {
        format!("{HEAD}{back}")
    }

    #[test]
    fn no_sendonly_means_no_backchannel() {
        assert!(backchannels(HEAD).is_empty());
    }

    #[test]
    fn pcmu_backchannel_is_supported() {
        let s = sdp(
            "m=audio 0 RTP/AVP 0\r\na=control:trackID=3\r\na=rtpmap:0 PCMU/8000\r\na=sendonly\r\n",
        );
        let b = backchannels(&s);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].media_index, 2);
        assert_eq!(b[0].codec(), Some(TalkCodec::Mulaw));
    }

    #[test]
    fn pcma_backchannel_without_rtpmap_uses_the_static_type() {
        let s = sdp("m=audio 0 RTP/AVP 8\r\na=sendonly\r\n");
        let b = backchannels(&s);
        assert_eq!(b[0].formats[0].encoding, "PCMA");
        assert_eq!(b[0].codec(), Some(TalkCodec::Alaw));
    }

    #[test]
    fn aac_backchannel_is_reported_but_unsupported() {
        let s = sdp(
            "m=audio 0 RTP/AVP 97\r\na=rtpmap:97 mpeg4-generic/16000/1\r\n\
             a=fmtp:97 streamtype=5\r\na=sendonly\r\n",
        );
        let b = backchannels(&s);
        assert_eq!(b.len(), 1);
        assert_eq!(
            b[0].formats[0],
            Format {
                payload_type: 97,
                encoding: "MPEG4-GENERIC".into(),
                clock_rate: 16000,
                channels: 1
            }
        );
        assert_eq!(b[0].codec(), None);
    }

    #[test]
    fn only_the_first_format_decides() {
        let s = sdp("m=audio 0 RTP/AVP 97 0\r\na=rtpmap:97 G726-32/8000\r\na=sendonly\r\n");
        let b = backchannels(&s);
        assert_eq!(b[0].formats.len(), 2);
        assert_eq!(b[0].formats[1].codec(), Some(TalkCodec::Mulaw));
        assert_eq!(b[0].codec(), None);
    }

    #[test]
    fn pcmu_at_another_rate_is_unsupported() {
        let s = sdp("m=audio 0 RTP/AVP 98\r\na=rtpmap:98 PCMU/16000\r\na=sendonly\r\n");
        assert_eq!(backchannels(&s)[0].codec(), None);
    }

    #[test]
    fn session_level_sendonly_applies_to_audio_without_its_own() {
        let s = "v=0\r\ns=x\r\na=sendonly\r\nm=audio 0 RTP/AVP 0\r\n\
                 m=audio 0 RTP/AVP 8\r\na=recvonly\r\n";
        let b = backchannels(s);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].media_index, 0);
    }

    #[test]
    fn sendonly_video_is_ignored() {
        let s = sdp("m=video 0 RTP/AVP 96\r\na=sendonly\r\n");
        assert!(backchannels(&s).is_empty());
    }
}
