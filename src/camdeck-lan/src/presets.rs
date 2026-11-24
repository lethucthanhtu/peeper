//! Owner: T9. Brand presets loaded from presets.toml.

use std::sync::OnceLock;

use camdeck_core::caps::StreamId;
use camdeck_core::error::Error;
use camdeck_core::ids::PresetKey;
use camdeck_core::source::{QuirkSet, RtspUrl};
use serde::Deserialize;

/// A brand's RTSP URL templates. Named to avoid a clash with the PTZ `camdeck_core::Preset`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlPreset {
    pub key: PresetKey,
    /// Path (with optional query) of the main stream; empty means the user enters it.
    pub main: String,
    pub sub: Option<String>,
    pub default_user: Option<String>,
    pub quirks: QuirkSet,
    pub hint_vi: Option<String>,
}

#[derive(Deserialize)]
struct PresetFile {
    preset: Vec<RawPreset>,
}

#[derive(Deserialize)]
struct RawPreset {
    key: String,
    main: String,
    sub: Option<String>,
    default_user: Option<String>,
    #[serde(default)]
    lenient_sdp: bool,
    hint_vi: Option<String>,
}

impl From<RawPreset> for UrlPreset {
    fn from(r: RawPreset) -> Self {
        UrlPreset {
            key: PresetKey::new(r.key),
            main: r.main,
            sub: r.sub,
            default_user: r.default_user,
            quirks: QuirkSet {
                lenient_sdp: r.lenient_sdp,
            },
            hint_vi: r.hint_vi,
        }
    }
}

/// All presets, parsed once from the embedded `presets.toml`.
pub fn presets() -> &'static [UrlPreset] {
    static PRESETS: OnceLock<Vec<UrlPreset>> = OnceLock::new();
    #[allow(
        clippy::expect_used,
        reason = "the file is embedded and checked by tests"
    )]
    PRESETS.get_or_init(|| {
        let file: PresetFile = toml::from_str(include_str!("../presets.toml"))
            .expect("embedded presets.toml is valid (checked by tests)");
        file.preset.into_iter().map(UrlPreset::from).collect()
    })
}

pub fn preset(key: &PresetKey) -> Option<&'static UrlPreset> {
    presets().iter().find(|p| &p.key == key)
}

/// Builds `rtsp://host:port<path>` for a stream. `override_path` wins over the template.
/// The URL never carries credentials; errors never echo the host or path.
pub fn preset_url(
    p: &UrlPreset,
    host: &str,
    port: u16,
    stream: &StreamId,
    override_path: Option<&str>,
) -> Result<RtspUrl, Error> {
    let template = match stream {
        StreamId::Main => Some(p.main.as_str()),
        StreamId::Sub => p.sub.as_deref(),
        StreamId::Other(_) => None,
    };
    let path = override_path
        .or(template)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::Protocol("preset has no path for this stream".into()))?;
    let host = host.trim();
    if host.is_empty() || host.contains(['@', '/', '?', '#']) {
        return Err(Error::Protocol("invalid camera host".into()));
    }
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let slash = if path.starts_with('/') { "" } else { "/" };
    RtspUrl::parse(&format!("rtsp://{host}:{port}{slash}{path}"))
}

/// Maps an ONVIF manufacturer string to a preset key, case-insensitively.
pub fn suggest_preset(manufacturer: &str) -> Option<PresetKey> {
    let m = manufacturer.trim().to_ascii_lowercase();
    let key = if m.contains("ezviz") || m.contains("hikvision") {
        "ezviz-h8c"
    } else if m.contains("dahua") || m.contains("imou") || m.contains("lechange") {
        "dahua-imou"
    } else {
        return None;
    };
    Some(PresetKey::from(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::caps::StreamId;
    use camdeck_core::error::Error;

    #[test]
    fn h8c_preset_urls() {
        let p = preset(&"ezviz-h8c".into()).unwrap();
        assert_eq!(
            preset_url(p, "192.168.1.20", 554, &StreamId::Main, None)
                .unwrap()
                .as_url()
                .as_str(),
            "rtsp://192.168.1.20:554/Streaming/Channels/101"
        );
        assert_eq!(
            preset_url(p, "192.168.1.20", 554, &StreamId::Sub, None)
                .unwrap()
                .as_url()
                .path(),
            "/Streaming/Channels/102"
        );
        assert!(p.quirks.lenient_sdp);
    }

    #[test]
    fn imou_preset_sub_query() {
        let p = preset(&"dahua-imou".into()).unwrap();
        let u = preset_url(p, "192.168.1.21", 554, &StreamId::Sub, None).unwrap();
        assert_eq!(
            u.as_url().as_str(),
            "rtsp://192.168.1.21:554/cam/realmonitor?channel=1&subtype=1"
        );
        let m = preset_url(p, "192.168.1.21", 554, &StreamId::Main, None).unwrap();
        assert_eq!(m.as_url().query(), Some("channel=1&subtype=0"));
    }

    #[test]
    fn generic_requires_override_path() {
        let p = preset(&"generic".into()).unwrap();
        assert!(matches!(
            preset_url(p, "192.168.1.30", 554, &StreamId::Main, None),
            Err(Error::Protocol(_))
        ));
        let u = preset_url(p, "192.168.1.30", 8554, &StreamId::Main, Some("live/ch0")).unwrap();
        assert_eq!(u.as_url().as_str(), "rtsp://192.168.1.30:8554/live/ch0");
    }

    #[test]
    fn override_path_wins_and_ipv6_is_bracketed() {
        let p = preset(&"ezviz-h8c".into()).unwrap();
        let u = preset_url(p, "fe80::1", 554, &StreamId::Main, Some("/x")).unwrap();
        assert_eq!(u.as_url().as_str(), "rtsp://[fe80::1]:554/x");
    }

    #[test]
    fn unknown_stream_without_template_is_protocol_error() {
        let p = preset(&"ezviz-h8c".into()).unwrap();
        assert!(matches!(
            preset_url(
                p,
                "192.168.1.20",
                554,
                &StreamId::Other("third".into()),
                None
            ),
            Err(Error::Protocol(_))
        ));
    }

    #[test]
    fn suggest_preset_by_manufacturer() {
        assert_eq!(suggest_preset("EZVIZ").unwrap().0.as_ref(), "ezviz-h8c");
        assert_eq!(suggest_preset("hikvision").unwrap().0.as_ref(), "ezviz-h8c");
        assert_eq!(suggest_preset("Dahua").unwrap().0.as_ref(), "dahua-imou");
        assert_eq!(suggest_preset("IMOU").unwrap().0.as_ref(), "dahua-imou");
        assert_eq!(suggest_preset("Lechange").unwrap().0.as_ref(), "dahua-imou");
        assert!(suggest_preset("Acme").is_none());
    }

    #[test]
    fn all_three_presets_load() {
        let keys: Vec<&str> = presets().iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, ["ezviz-h8c", "dahua-imou", "generic"]);
        assert!(preset(&"ezviz-h8c".into()).unwrap().hint_vi.is_some());
    }
}
