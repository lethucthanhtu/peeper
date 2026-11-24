//! Owner: T9. ONVIF response parsing.
//!
//! Responses are read into a tiny element tree keyed by local names, so namespace
//! prefixes (`tt:`, `tr2:`, `env:`, `SOAP-ENV:` ...) never matter. Error texts never
//! echo response content that could hold a URL or a secret.

use std::time::SystemTime;

use camdeck_core::caps::{CapabilityKind, Codec};
use camdeck_core::error::Error;
use camdeck_core::ids::PresetId;
use camdeck_core::source::RtspUrl;
use quick_xml::Reader;
use quick_xml::events::Event;
use url::Url;

/// Deepest element nesting accepted; real ONVIF responses stay well below this.
const MAX_DEPTH: usize = 64;
/// Longest vendor fault reason kept in `Error::Vendor`.
const MAX_REASON_CHARS: usize = 160;

#[derive(Debug, Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    /// First descendant (depth-first, self excluded) with this local name.
    fn find(&self, name: &str) -> Option<&Node> {
        self.children.iter().find_map(|c| {
            if c.name == name {
                Some(c)
            } else {
                c.find(name)
            }
        })
    }

    /// All descendants with this local name, in document order; matches are not searched inside.
    fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            } else {
                c.find_all(name, out);
            }
        }
    }

    fn all(&self, name: &str) -> Vec<&Node> {
        let mut out = Vec::new();
        self.find_all(name, &mut out);
        out
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn text(&self) -> &str {
        self.text.trim()
    }

    fn find_text(&self, name: &str) -> Option<&str> {
        self.find(name).map(Node::text)
    }

    fn find_num<T: std::str::FromStr>(&self, name: &str) -> Option<T> {
        self.find_text(name).and_then(|t| t.parse().ok())
    }
}

fn bad_xml() -> Error {
    Error::Protocol("malformed ONVIF response".into())
}

/// Parses a document into a synthetic root node whose children are the top-level elements.
fn parse_tree(xml: &[u8]) -> Result<Node, Error> {
    let s = std::str::from_utf8(xml).map_err(|_| bad_xml())?;
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    let mut reader = Reader::from_str(s);
    let mut stack: Vec<Node> = vec![Node::default()];
    loop {
        match reader.read_event().map_err(|_| bad_xml())? {
            Event::Start(e) => {
                if stack.len() > MAX_DEPTH {
                    return Err(bad_xml());
                }
                let node = start_node(&e)?;
                stack.push(node);
            }
            Event::Empty(e) => {
                let node = start_node(&e)?;
                stack.last_mut().ok_or_else(bad_xml)?.children.push(node);
            }
            Event::End(_) => {
                let node = stack.pop().ok_or_else(bad_xml)?;
                stack.last_mut().ok_or_else(bad_xml)?.children.push(node);
            }
            Event::Text(t) => {
                let top = stack.last_mut().ok_or_else(bad_xml)?;
                top.text.push_str(&t.xml10_content());
            }
            Event::CData(t) => {
                let top = stack.last_mut().ok_or_else(bad_xml)?;
                top.text.push_str(&t.xml10_content());
            }
            Event::GeneralRef(r) => {
                let ch = if r.is_char_ref() {
                    r.resolve_char_ref().map_err(|_| bad_xml())?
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
                let top = stack.last_mut().ok_or_else(bad_xml)?;
                if let Some(c) = ch {
                    top.text.push(c);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err(bad_xml());
    }
    stack.pop().ok_or_else(bad_xml)
}

fn start_node(e: &quick_xml::events::BytesStart<'_>) -> Result<Node, Error> {
    let mut attrs = Vec::new();
    for a in e.attributes() {
        let a = a.map_err(|_| bad_xml())?;
        let key = a.key.local_name().as_ref().to_owned();
        let value = a
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|_| bad_xml())?
            .into_owned();
        attrs.push((key, value));
    }
    Ok(Node {
        name: e.local_name().as_ref().to_owned(),
        attrs,
        text: String::new(),
        children: Vec::new(),
    })
}

/// The device clock (UTC) from a GetSystemDateAndTime response.
pub fn parse_system_time(xml: &[u8]) -> Result<SystemTime, Error> {
    let missing = || Error::Protocol("response has no valid UTCDateTime".into());
    let root = parse_tree(xml)?;
    let utc = root.find("UTCDateTime").ok_or_else(missing)?;
    let date = utc.child("Date").ok_or_else(missing)?;
    let tod = utc.child("Time").ok_or_else(missing)?;
    let year: i32 = date.find_num("Year").ok_or_else(missing)?;
    let month: u8 = date.find_num("Month").ok_or_else(missing)?;
    let day: u8 = date.find_num("Day").ok_or_else(missing)?;
    let hour: u8 = tod.find_num("Hour").ok_or_else(missing)?;
    let minute: u8 = tod.find_num("Minute").ok_or_else(missing)?;
    let second: u8 = tod.find_num("Second").ok_or_else(missing)?;
    let month = time::Month::try_from(month).map_err(|_| missing())?;
    let date = time::Date::from_calendar_date(year, month, day).map_err(|_| missing())?;
    let tod = time::Time::from_hms(hour, minute, second).map_err(|_| missing())?;
    Ok(SystemTime::from(
        time::PrimitiveDateTime::new(date, tod).assume_utc(),
    ))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceInfoXml {
    pub manufacturer: String,
    pub model: String,
    pub firmware: String,
    pub serial: String,
}

pub fn parse_device_info(xml: &[u8]) -> Result<DeviceInfoXml, Error> {
    let root = parse_tree(xml)?;
    let resp = root
        .find("GetDeviceInformationResponse")
        .ok_or_else(|| Error::Protocol("response is not GetDeviceInformation".into()))?;
    let text = |n: &str| resp.find_text(n).unwrap_or_default().to_owned();
    Ok(DeviceInfoXml {
        manufacturer: text("Manufacturer"),
        model: text("Model"),
        firmware: text("FirmwareVersion"),
        serial: text("SerialNumber"),
    })
}

/// Service endpoints. XAddrs are kept as reported; callers run [`check_xaddr`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Services {
    pub media2: Option<Url>,
    pub media: Option<Url>,
    pub ptz: Option<Url>,
}

/// Reads a GetServices or a GetCapabilities response. Malformed input gives no services.
pub fn parse_services(xml: &[u8]) -> Services {
    let Ok(root) = parse_tree(xml) else {
        return Services::default();
    };
    let url = |n: Option<&Node>| n.and_then(|x| Url::parse(x.text()).ok());
    let mut s = Services::default();
    for svc in root.all("Service") {
        let addr = url(svc.child("XAddr"));
        match svc.child("Namespace").map(Node::text) {
            Some("http://www.onvif.org/ver20/media/wsdl") => s.media2 = s.media2.or(addr),
            Some("http://www.onvif.org/ver10/media/wsdl") => s.media = s.media.or(addr),
            Some("http://www.onvif.org/ver20/ptz/wsdl") => s.ptz = s.ptz.or(addr),
            _ => {}
        }
    }
    if let Some(caps) = root.find("Capabilities") {
        if s.media.is_none() {
            s.media = url(caps.child("Media").and_then(|m| m.child("XAddr")));
        }
        if s.ptz.is_none() {
            s.ptz = url(caps.child("PTZ").and_then(|m| m.child("XAddr")));
        }
    }
    s
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub token: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub codec: Option<Codec>,
    pub has_ptz: bool,
    /// The profile carries an audio source or encoder configuration (the camera has a microphone).
    pub has_audio: bool,
}

fn codec(s: &str) -> Option<Codec> {
    match s.to_ascii_uppercase().as_str() {
        "H264" | "H.264" => Some(Codec::H264),
        "H265" | "H.265" | "HEVC" => Some(Codec::H265),
        _ => None,
    }
}

/// Profile children that mean the camera has a microphone: Media1 configurations and Media2
/// `Configurations/*` entries.
const AUDIO_NODES: [&str; 4] = [
    "AudioEncoderConfiguration",
    "AudioSourceConfiguration",
    "AudioEncoder",
    "AudioSource",
];

/// Media1 (`VideoEncoderConfiguration`, `PTZConfiguration`, `AudioEncoderConfiguration`) or Media2
/// (`Configurations/VideoEncoder`, `Configurations/PTZ`, `Configurations/AudioEncoder`) profiles.
pub fn parse_profiles(xml: &[u8]) -> Vec<Profile> {
    let Ok(root) = parse_tree(xml) else {
        return Vec::new();
    };
    root.all("Profiles")
        .into_iter()
        .filter_map(|p| {
            let token = p.attr("token")?.to_owned();
            let enc = p
                .find("VideoEncoderConfiguration")
                .or_else(|| p.find("VideoEncoder"));
            let res = enc.and_then(|e| e.child("Resolution"));
            Some(Profile {
                token,
                width: res.and_then(|r| r.find_num("Width")),
                height: res.and_then(|r| r.find_num("Height")),
                codec: enc.and_then(|e| e.find_text("Encoding")).and_then(codec),
                has_ptz: p.find("PTZConfiguration").is_some() || p.find("PTZ").is_some(),
                has_audio: AUDIO_NODES.iter().any(|n| p.find(n).is_some()),
            })
        })
        .collect()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The stream URI from a Media1 or Media2 GetStreamUri response. Userinfo is stripped:
/// the username is returned, the password is dropped and never leaves this function.
pub fn parse_stream_uri(xml: &[u8]) -> Result<(RtspUrl, Option<String>), Error> {
    let root = parse_tree(xml)?;
    let resp = root
        .find("GetStreamUriResponse")
        .ok_or_else(|| Error::Protocol("response is not GetStreamUri".into()))?;
    let raw = resp
        .find_text("Uri")
        .ok_or_else(|| Error::Protocol("GetStreamUri response has no Uri".into()))?;
    let mut url = Url::parse(raw).map_err(|_| Error::Protocol("stream URI is invalid".into()))?;
    let user = Some(percent_decode(url.username())).filter(|u| !u.is_empty());
    if url.set_password(None).is_err() || url.set_username("").is_err() {
        return Err(Error::Protocol("stream URI is invalid".into()));
    }
    Ok((RtspUrl::parse(url.as_str())?, user))
}

/// A PTZ preset as reported by the device. Local stand-in for `camdeck_core::Preset` (T5),
/// which is not on main yet; T14 maps it one to one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PtzPreset {
    pub id: PresetId,
    pub name: String,
}

pub fn parse_presets(xml: &[u8]) -> Vec<PtzPreset> {
    let Ok(root) = parse_tree(xml) else {
        return Vec::new();
    };
    root.all("Preset")
        .into_iter()
        .filter_map(|p| {
            Some(PtzPreset {
                id: PresetId::from(p.attr("token")?),
                name: p
                    .child("Name")
                    .map(Node::text)
                    .unwrap_or_default()
                    .to_owned(),
            })
        })
        .collect()
}

/// Parses `<PresetToken>` from an ONVIF `SetPresetResponse`.
pub fn parse_set_preset(xml: &[u8]) -> Option<PresetId> {
    let root = parse_tree(xml).ok()?;
    let token = root.find_text("PresetToken")?.trim();
    (!token.is_empty()).then(|| PresetId::from(token))
}

/// Whether a `GetNodesResponse` advertises a continuous zoom velocity space on any node.
/// A body that does not parse reports no zoom.
pub fn parse_zoom_support(xml: &[u8]) -> bool {
    parse_tree(xml).is_ok_and(|root| {
        root.all("SupportedPTZSpaces")
            .iter()
            .any(|s| s.child("ContinuousZoomVelocitySpace").is_some())
    })
}

/// Maps a SOAP 1.1/1.2 fault to an error; `None` when the body is not a fault.
pub fn parse_fault(xml: &[u8]) -> Option<Error> {
    let root = parse_tree(xml).ok()?;
    let fault = root.find("Fault")?;
    // SOAP 1.2: Code/Value, then each nested Subcode/Value, outermost first.
    // SOAP 1.1: faultcode.
    let mut codes: Vec<&str> = Vec::new();
    let mut cur = fault.child("Code");
    while let Some(c) = cur {
        if let Some(v) = c.child("Value") {
            codes.push(v.text());
        }
        cur = c.child("Subcode");
    }
    if let Some(c) = fault.child("faultcode") {
        codes.push(c.text());
    }
    let local_part = |c: &str| c.rsplit(':').next().unwrap_or(c).to_owned();
    let locals: Vec<String> = codes.iter().map(|c| local_part(c)).collect();
    let has = |n: &str| locals.iter().any(|c| c == n);
    if has("ActionNotSupported") || has("NoProfile") || has("NotSupported") {
        return Some(Error::NotSupported {
            capability: CapabilityKind::Other,
        });
    }
    if has("NotAuthorized")
        || has("SenderNotAuthorized")
        || has("FailedAuthentication")
        || has("InvalidSecurityToken")
    {
        return Some(Error::Auth { user_action: true });
    }
    let reason = fault
        .find("Reason")
        .and_then(|r| r.find_text("Text"))
        .or_else(|| fault.child("faultstring").map(Node::text))
        .unwrap_or_default();
    Some(Error::Vendor {
        code: locals.last().cloned().unwrap_or_default(),
        message: reason.chars().take(MAX_REASON_CHARS).collect(),
    })
}

/// Validates a service address. HTTPS is not supported in v1, so it maps to the same
/// `NotSupported { Live }` T14 uses; the UI shows the "use HTTP" hint for it.
pub fn check_xaddr(xaddr: &str) -> Result<Url, Error> {
    let url = Url::parse(xaddr.trim())
        .map_err(|_| Error::Protocol("service address is invalid".into()))?;
    match url.scheme() {
        "http" if url.host_str().is_some_and(|h| !h.is_empty()) => Ok(url),
        "https" => Err(Error::NotSupported {
            capability: CapabilityKind::Live,
        }),
        _ => Err(Error::Protocol("service address is not an http URL".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::caps::{CapabilityKind, Codec};
    use camdeck_core::error::Error;
    use std::time::{Duration, UNIX_EPOCH};

    macro_rules! fixture {
        ($name:literal) => {
            include_bytes!(concat!("../../../../tests/fixtures/onvif/", $name))
        };
    }

    const FAULT: &[u8] = fixture!("fault_action_not_supported.xml");

    #[test]
    fn zoom_support_follows_the_node_spaces() {
        let pan_tilt_only = br#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:tt="http://www.onvif.org/ver10/schema" xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl"><s:Body><tptz:GetNodesResponse><tptz:PTZNode token="PTZNODETOKEN"><tt:Name>PTZNODE</tt:Name><tt:SupportedPTZSpaces><tt:ContinuousPanTiltVelocitySpace><tt:URI>http://www.onvif.org/ver10/tptz/PanTiltSpaces/VelocityGenericSpace</tt:URI></tt:ContinuousPanTiltVelocitySpace></tt:SupportedPTZSpaces><tt:MaximumNumberOfPresets>255</tt:MaximumNumberOfPresets></tptz:PTZNode></tptz:GetNodesResponse></s:Body></s:Envelope>"#;
        let with_zoom = br#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:tt="http://www.onvif.org/ver10/schema" xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl"><s:Body><tptz:GetNodesResponse><tptz:PTZNode token="N"><tt:SupportedPTZSpaces><tt:ContinuousPanTiltVelocitySpace><tt:URI>u</tt:URI></tt:ContinuousPanTiltVelocitySpace><tt:ContinuousZoomVelocitySpace><tt:URI>http://www.onvif.org/ver10/tptz/ZoomSpaces/VelocityGenericSpace</tt:URI></tt:ContinuousZoomVelocitySpace></tt:SupportedPTZSpaces></tptz:PTZNode></tptz:GetNodesResponse></s:Body></s:Envelope>"#;
        assert!(!parse_zoom_support(pan_tilt_only));
        assert!(parse_zoom_support(with_zoom));
        assert!(!parse_zoom_support(b"not xml <"));
    }

    #[test]
    fn system_time_is_utc() {
        let t = parse_system_time(fixture!("system_date_and_time.xml")).unwrap();
        assert_eq!(t, UNIX_EPOCH + Duration::from_secs(1_284_623_445));
        assert!(matches!(
            parse_system_time(fixture!("device_information.xml")),
            Err(Error::Protocol(_))
        ));
    }

    #[test]
    fn device_info_fields() {
        let d = parse_device_info(fixture!("device_information.xml")).unwrap();
        assert_eq!(d.manufacturer, "EZVIZ");
        assert_eq!(d.model, "CS-H8c-R100-1K3WKFL");
        assert_eq!(d.firmware, "V5.3.8 build 240101");
        assert_eq!(d.serial, "FAKE-SERIAL-0001");
    }

    #[test]
    fn services_from_get_services_and_get_capabilities() {
        let s = parse_services(fixture!("services.xml"));
        assert_eq!(
            s.media2.unwrap().as_str(),
            "http://192.168.1.20/onvif/Media2"
        );
        assert_eq!(s.media.unwrap().as_str(), "http://192.168.1.20/onvif/Media");
        assert_eq!(s.ptz.unwrap().as_str(), "http://192.168.1.20/onvif/PTZ");
        let c = parse_services(fixture!("capabilities.xml"));
        assert!(c.media2.is_none());
        assert_eq!(
            c.media.unwrap().as_str(),
            "http://192.168.1.21/onvif/media_service"
        );
        assert_eq!(
            c.ptz.unwrap().as_str(),
            "http://192.168.1.21/onvif/ptz_service"
        );
    }

    #[test]
    fn profiles_media1_and_media2() {
        let p1 = parse_profiles(fixture!("profiles_media1.xml"));
        assert_eq!(p1.len(), 2);
        assert_eq!(p1[0].token, "Profile_1");
        assert_eq!((p1[0].width, p1[0].height), (Some(2560), Some(1440)));
        assert_eq!(p1[0].codec, Some(Codec::H264));
        assert!(p1[0].has_ptz);
        assert!(!p1[1].has_ptz);
        assert_eq!(p1[1].width, Some(640));
        let p2 = parse_profiles(fixture!("profiles_media2.xml"));
        assert_eq!(p2.len(), 2);
        assert_eq!(p2[0].codec, Some(Codec::H265));
        assert!(p2[0].has_ptz);
        assert_eq!(p2[1].codec, Some(Codec::H264));
        assert_eq!(p2[1].height, Some(360));
    }

    const AUDIO_MEDIA1: &[u8] = br#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:trt="http://www.onvif.org/ver10/media/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema"><s:Body><trt:GetProfilesResponse><trt:Profiles token="P1" fixed="true"><tt:Name>main</tt:Name><tt:VideoEncoderConfiguration token="V1"><tt:Encoding>H264</tt:Encoding><tt:Resolution><tt:Width>1920</tt:Width><tt:Height>1080</tt:Height></tt:Resolution></tt:VideoEncoderConfiguration><tt:AudioSourceConfiguration token="AS1"><tt:SourceToken>A</tt:SourceToken></tt:AudioSourceConfiguration><tt:AudioEncoderConfiguration token="AE1"><tt:Encoding>G711</tt:Encoding></tt:AudioEncoderConfiguration></trt:Profiles><trt:Profiles token="P2" fixed="true"><tt:Name>sub</tt:Name><tt:VideoEncoderConfiguration token="V2"><tt:Encoding>H264</tt:Encoding><tt:Resolution><tt:Width>640</tt:Width><tt:Height>360</tt:Height></tt:Resolution></tt:VideoEncoderConfiguration></trt:Profiles></trt:GetProfilesResponse></s:Body></s:Envelope>"#;

    const AUDIO_MEDIA2: &[u8] = br#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:tr2="http://www.onvif.org/ver20/media/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema"><s:Body><tr2:GetProfilesResponse><tr2:Profiles token="P1" fixed="true"><tr2:Name>main</tr2:Name><tr2:Configurations><tr2:VideoEncoder token="V1"><tt:Encoding>H265</tt:Encoding><tt:Resolution><tt:Width>2560</tt:Width><tt:Height>1440</tt:Height></tt:Resolution></tr2:VideoEncoder><tr2:AudioEncoder token="AE1"><tt:Encoding>AAC</tt:Encoding></tr2:AudioEncoder></tr2:Configurations></tr2:Profiles></tr2:GetProfilesResponse></s:Body></s:Envelope>"#;

    #[test]
    fn profiles_with_audio_configuration_are_flagged() {
        let p1 = parse_profiles(AUDIO_MEDIA1);
        assert_eq!(p1.len(), 2);
        assert!(p1[0].has_audio);
        assert!(!p1[1].has_audio);
        let p2 = parse_profiles(AUDIO_MEDIA2);
        assert_eq!(p2.len(), 1);
        assert!(p2[0].has_audio);
    }

    #[test]
    fn profiles_without_audio_configuration_are_not_flagged() {
        for p in parse_profiles(fixture!("profiles_media1.xml"))
            .into_iter()
            .chain(parse_profiles(fixture!("profiles_media2.xml")))
        {
            assert!(!p.has_audio, "{}", p.token);
        }
    }

    #[test]
    fn stream_uri_media1_and_media2() {
        let (u, user) = parse_stream_uri(fixture!("stream_uri_media1.xml")).unwrap();
        assert_eq!(
            u.as_url().as_str(),
            "rtsp://192.168.1.20:554/Streaming/Channels/101?transportmode=unicast&profile=Profile_1"
        );
        assert!(user.is_none());
        let (u2, _) = parse_stream_uri(fixture!("stream_uri_media2.xml")).unwrap();
        assert_eq!(
            u2.as_url().query(),
            Some("channel=1&subtype=1&unicast=true&proto=Onvif")
        );
    }

    #[test]
    fn stream_uri_userinfo_stripped() {
        let (u, user) = parse_stream_uri(include_bytes!(
            "../../../../tests/fixtures/onvif/stream_uri_userinfo.xml"
        ))
        .unwrap();
        assert!(!u.as_url().as_str().contains('@'));
        assert!(!u.as_url().as_str().contains("FAKE-CODE-123"));
        assert_eq!(user.as_deref(), Some("admin"));
    }

    #[test]
    fn presets_parsed() {
        let p = parse_presets(fixture!("presets.xml"));
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].id.as_str(), "1");
        assert_eq!(p[0].name, "Cổng trước");
        assert_eq!(p[1].name, "Garage & yard");
        assert_eq!(p[2].id.as_str(), "3");
        assert_eq!(p[2].name, "");
    }

    #[test]
    fn fault_maps_to_not_supported() {
        assert!(matches!(
            parse_fault(FAULT),
            Some(Error::NotSupported { .. })
        ));
    }

    #[test]
    fn fault_not_authorized_maps_to_auth() {
        assert_eq!(
            parse_fault(fixture!("fault_not_authorized.xml")),
            Some(Error::Auth { user_action: true })
        );
        assert!(parse_fault(fixture!("device_information.xml")).is_none());
    }

    #[test]
    fn https_xaddr_is_not_supported_live() {
        assert_eq!(
            check_xaddr("https://192.168.1.20/onvif/device_service"),
            Err(Error::NotSupported {
                capability: CapabilityKind::Live
            })
        );
        assert!(check_xaddr("http://192.168.1.20/onvif/device_service").is_ok());
        assert!(matches!(check_xaddr("ftp://x/"), Err(Error::Protocol(_))));
    }

    #[test]
    fn parse_set_preset_extracts_token() {
        let xml = br#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl"><s:Body><tptz:SetPresetResponse><tptz:PresetToken> 7 </tptz:PresetToken></tptz:SetPresetResponse></s:Body></s:Envelope>"#;
        assert_eq!(parse_set_preset(xml), Some(PresetId::from("7")));
        assert_eq!(parse_set_preset(b"<Empty/>"), None);
    }
}
