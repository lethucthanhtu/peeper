//! Owner: T14. ONVIF Media2 (preferred) and Media1: profiles, stream and snapshot URIs.

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::source::RtspUrl;
use camdeck_core::traits::Image;
use quick_xml::Reader;
use quick_xml::events::Event;
use url::Url;

use super::OnvifClient;
use super::parse::{Profile, parse_profiles, parse_stream_uri};
use super::soap;

/// Largest device snapshot accepted.
const MAX_SNAPSHOT_BYTES: usize = 8 * 1024 * 1024;

impl OnvifClient {
    /// The media service address and whether it is Media2.
    async fn media_endpoint(&self) -> Result<(Url, bool), Error> {
        let s = self.services().await?;
        match (&s.media2, &s.media) {
            (Some(u), _) => Ok((u.clone(), true)),
            (None, Some(u)) => Ok((u.clone(), false)),
            (None, None) => Err(Error::NotSupported {
                capability: CapabilityKind::Live,
            }),
        }
    }

    pub async fn profiles(&self) -> Result<Vec<Profile>, Error> {
        let (url, m2) = self.media_endpoint().await?;
        let bytes = self.call(&url, &soap::get_profiles(m2)).await?;
        Ok(parse_profiles(&bytes))
    }

    /// The RTSP URL of a profile without userinfo, and the user name the device put in it.
    pub async fn stream_uri(&self, token: &str) -> Result<(RtspUrl, Option<String>), Error> {
        let (url, m2) = self.media_endpoint().await?;
        let bytes = self.call(&url, &soap::get_stream_uri(token, m2)).await?;
        parse_stream_uri(&bytes)
    }

    /// The device snapshot address, rebased onto the configured host. `None` when the
    /// device has no snapshot or reports one this client cannot use.
    pub async fn snapshot_uri(&self, token: &str) -> Result<Option<Url>, Error> {
        let (url, m2) = self.media_endpoint().await?;
        let bytes = match self.call(&url, &soap::get_snapshot_uri(token, m2)).await {
            Ok(b) => b,
            Err(Error::NotSupported { .. } | Error::Vendor { .. } | Error::Protocol(_)) => {
                return Ok(None);
            }
            Err(e) => return Err(e),
        };
        Ok(first_uri(&bytes).and_then(|u| self.rebase(&u).ok()))
    }

    pub async fn fetch_snapshot(&self, url: &Url) -> Result<Image, Error> {
        let (mime, bytes) = self.get(url, MAX_SNAPSHOT_BYTES).await?;
        let mime = match mime.as_deref() {
            Some("image/png") => "image/png",
            _ => "image/jpeg",
        };
        Ok(Image { mime, bytes })
    }
}

/// Text of the first `Uri` element, with entities resolved.
fn first_uri(xml: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(xml).ok()?;
    let mut reader = Reader::from_str(s.strip_prefix('\u{feff}').unwrap_or(s));
    let mut inside = false;
    let mut text = String::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) if e.local_name().into_inner() == "Uri" => inside = true,
            Event::Text(t) if inside => text.push_str(&t.xml10_content()),
            Event::CData(t) if inside => text.push_str(&t.xml10_content()),
            Event::GeneralRef(r) if inside => {
                let c = if r.is_char_ref() {
                    r.resolve_char_ref().ok()?
                } else {
                    match r.xml10_content().as_ref() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        _ => None,
                    }
                };
                text.push(c?);
            }
            Event::End(e) if inside && e.local_name().into_inner() == "Uri" => {
                let t = text.trim();
                return (!t.is_empty()).then(|| t.to_owned());
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::first_uri;

    #[test]
    fn first_uri_resolves_entities() {
        let xml = br#"<a:Envelope xmlns:a="x"><a:Body><b:R xmlns:b="y"><b:Uri> http://h/snap?a=1&amp;b=2&#38;c=3 </b:Uri></b:R></a:Body></a:Envelope>"#;
        assert_eq!(first_uri(xml).as_deref(), Some("http://h/snap?a=1&b=2&c=3"));
        assert_eq!(first_uri(b"<x/>"), None);
    }
}
