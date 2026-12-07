//! SOAP envelope building and fault parsing.
//!
//! Request bodies are plain strings; every caller-supplied value is XML-escaped.
//! Fault parsing lives in [`super::parse::parse_fault`].

use std::time::Duration;

use camdeck_core::ids::PresetId;

pub const SOAP12_NS: &str = "http://www.w3.org/2003/05/soap-envelope";
pub const DEVICE_NS: &str = "http://www.onvif.org/ver10/device/wsdl";
pub const MEDIA1_NS: &str = "http://www.onvif.org/ver10/media/wsdl";
pub const MEDIA2_NS: &str = "http://www.onvif.org/ver20/media/wsdl";
pub const PTZ_NS: &str = "http://www.onvif.org/ver20/ptz/wsdl";
pub const SCHEMA_NS: &str = "http://www.onvif.org/ver10/schema";
pub const ANALYTICS_NS: &str = "http://www.onvif.org/ver20/analytics/wsdl";

/// Escapes text for XML element content and attribute values.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// A SOAP 1.2 envelope. `header` is inserted verbatim (e.g. the WS-Security header).
pub fn envelope(header: Option<&str>, body: &str) -> String {
    let header = header
        .map(|h| format!("<s:Header>{h}</s:Header>"))
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><s:Envelope xmlns:s="{SOAP12_NS}">{header}<s:Body>{body}</s:Body></s:Envelope>"#
    )
}

pub fn get_system_date_and_time() -> String {
    format!(r#"<tds:GetSystemDateAndTime xmlns:tds="{DEVICE_NS}"/>"#)
}

pub fn get_device_information() -> String {
    format!(r#"<tds:GetDeviceInformation xmlns:tds="{DEVICE_NS}"/>"#)
}

pub fn get_services() -> String {
    format!(
        r#"<tds:GetServices xmlns:tds="{DEVICE_NS}"><tds:IncludeCapability>false</tds:IncludeCapability></tds:GetServices>"#
    )
}

pub fn get_analytics_modules(config_token: &str) -> String {
    let token = xml_escape(config_token);
    format!(
        r#"<tan:GetAnalyticsModules xmlns:tan="{ANALYTICS_NS}"><tan:ConfigurationToken>{token}</tan:ConfigurationToken></tan:GetAnalyticsModules>"#
    )
}

pub fn get_rules(config_token: &str) -> String {
    let token = xml_escape(config_token);
    format!(
        r#"<tan:GetRules xmlns:tan="{ANALYTICS_NS}"><tan:ConfigurationToken>{token}</tan:ConfigurationToken></tan:GetRules>"#
    )
}

pub fn get_profiles(media2: bool) -> String {
    if media2 {
        format!(
            r#"<tr2:GetProfiles xmlns:tr2="{MEDIA2_NS}"><tr2:Type>All</tr2:Type></tr2:GetProfiles>"#
        )
    } else {
        format!(r#"<trt:GetProfiles xmlns:trt="{MEDIA1_NS}"/>"#)
    }
}

pub fn get_stream_uri(profile_token: &str, media2: bool) -> String {
    let token = xml_escape(profile_token);
    if media2 {
        format!(
            r#"<tr2:GetStreamUri xmlns:tr2="{MEDIA2_NS}"><tr2:Protocol>RtspUnicast</tr2:Protocol><tr2:ProfileToken>{token}</tr2:ProfileToken></tr2:GetStreamUri>"#
        )
    } else {
        format!(
            concat!(
                r#"<trt:GetStreamUri xmlns:trt="{m1}" xmlns:tt="{tt}">"#,
                "<trt:StreamSetup><tt:Stream>RTP-Unicast</tt:Stream>",
                "<tt:Transport><tt:Protocol>RTSP</tt:Protocol></tt:Transport></trt:StreamSetup>",
                "<trt:ProfileToken>{token}</trt:ProfileToken></trt:GetStreamUri>"
            ),
            m1 = MEDIA1_NS,
            tt = SCHEMA_NS,
            token = token,
        )
    }
}

pub fn get_snapshot_uri(profile_token: &str, media2: bool) -> String {
    let token = xml_escape(profile_token);
    if media2 {
        format!(
            r#"<tr2:GetSnapshotUri xmlns:tr2="{MEDIA2_NS}"><tr2:ProfileToken>{token}</tr2:ProfileToken></tr2:GetSnapshotUri>"#
        )
    } else {
        format!(
            r#"<trt:GetSnapshotUri xmlns:trt="{MEDIA1_NS}"><trt:ProfileToken>{token}</trt:ProfileToken></trt:GetSnapshotUri>"#
        )
    }
}

/// Clamps a velocity component to ONVIF's generic space `[-1, 1]`; NaN becomes 0.
fn velocity(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(-1.0, 1.0) }
}

/// `ContinuousMove` with generic-space velocities and an `xs:duration` timeout.
/// `zoom` is `None` for a node without a zoom space: the `Zoom` element is left out,
/// because fixed-lens cameras (EZVIZ H8c) fault on a zoom velocity they cannot apply.
pub fn continuous_move(
    profile: &str,
    pan: f32,
    tilt: f32,
    zoom: Option<f32>,
    timeout: Duration,
) -> String {
    let zoom = zoom.map_or(String::new(), |z| {
        format!(r#"<tt:Zoom x="{}"/>"#, velocity(z))
    });
    format!(
        concat!(
            r#"<tptz:ContinuousMove xmlns:tptz="{ptz}" xmlns:tt="{tt}">"#,
            "<tptz:ProfileToken>{token}</tptz:ProfileToken>",
            r#"<tptz:Velocity><tt:PanTilt x="{pan}" y="{tilt}"/>{zoom}</tptz:Velocity>"#,
            "<tptz:Timeout>PT{secs}S</tptz:Timeout></tptz:ContinuousMove>"
        ),
        ptz = PTZ_NS,
        tt = SCHEMA_NS,
        token = xml_escape(profile),
        pan = velocity(pan),
        tilt = velocity(tilt),
        zoom = zoom,
        secs = timeout.as_secs().max(1),
    )
}

/// `Stop` for pan/tilt, plus zoom when the node has a zoom space.
pub fn stop(profile: &str, zoom: bool) -> String {
    let zoom = if zoom {
        "<tptz:Zoom>true</tptz:Zoom>"
    } else {
        ""
    };
    format!(
        r#"<tptz:Stop xmlns:tptz="{PTZ_NS}"><tptz:ProfileToken>{}</tptz:ProfileToken><tptz:PanTilt>true</tptz:PanTilt>{zoom}</tptz:Stop>"#,
        xml_escape(profile)
    )
}

/// `GetNodes`: the PTZ nodes and the coordinate spaces each one supports.
pub fn get_nodes() -> String {
    format!(r#"<tptz:GetNodes xmlns:tptz="{PTZ_NS}"/>"#)
}

pub fn get_presets(profile: &str) -> String {
    format!(
        r#"<tptz:GetPresets xmlns:tptz="{PTZ_NS}"><tptz:ProfileToken>{}</tptz:ProfileToken></tptz:GetPresets>"#,
        xml_escape(profile)
    )
}

pub fn get_status(profile: &str) -> String {
    format!(
        r#"<tptz:GetStatus xmlns:tptz="{PTZ_NS}"><tptz:ProfileToken>{}</tptz:ProfileToken></tptz:GetStatus>"#,
        xml_escape(profile)
    )
}

pub fn goto_preset(profile: &str, preset: &PresetId) -> String {
    format!(
        r#"<tptz:GotoPreset xmlns:tptz="{PTZ_NS}"><tptz:ProfileToken>{}</tptz:ProfileToken><tptz:PresetToken>{}</tptz:PresetToken></tptz:GotoPreset>"#,
        xml_escape(profile),
        xml_escape(preset.as_str())
    )
}

pub fn set_preset(profile: &str, name: Option<&str>) -> String {
    let name_el = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("<tptz:PresetName>{}</tptz:PresetName>", xml_escape(s)))
        .unwrap_or_default();
    format!(
        r#"<tptz:SetPreset xmlns:tptz="{PTZ_NS}"><tptz:ProfileToken>{}</tptz:ProfileToken>{name_el}</tptz:SetPreset>"#,
        xml_escape(profile),
    )
}

pub fn remove_preset(profile: &str, preset: &PresetId) -> String {
    format!(
        r#"<tptz:RemovePreset xmlns:tptz="{PTZ_NS}"><tptz:ProfileToken>{}</tptz:ProfileToken><tptz:PresetToken>{}</tptz:PresetToken></tptz:RemovePreset>"#,
        xml_escape(profile),
        xml_escape(preset.as_str())
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn envelope_wraps_header_and_body() {
        let e = envelope(Some("<H/>"), &get_device_information());
        assert!(e.starts_with("<?xml"));
        assert!(e.contains("http://www.w3.org/2003/05/soap-envelope"));
        assert!(e.contains("<s:Header><H/></s:Header>"));
        assert!(e.contains("<tds:GetDeviceInformation "));
        assert!(!envelope(None, "<x/>").contains("Header"));
    }

    #[test]
    fn media_versions_pick_namespaces() {
        assert!(get_profiles(true).contains("http://www.onvif.org/ver20/media/wsdl"));
        assert!(get_profiles(true).contains("<tr2:Type>All</tr2:Type>"));
        assert!(get_profiles(false).contains("http://www.onvif.org/ver10/media/wsdl"));
        let s2 = get_stream_uri("Profile_1", true);
        assert!(s2.contains("<tr2:Protocol>RtspUnicast</tr2:Protocol>"));
        assert!(s2.contains("<tr2:ProfileToken>Profile_1</tr2:ProfileToken>"));
        let s1 = get_stream_uri("Profile_1", false);
        assert!(s1.contains("<tt:Stream>RTP-Unicast</tt:Stream>"));
        assert!(s1.contains("<tt:Protocol>RTSP</tt:Protocol>"));
        assert!(get_snapshot_uri("P&1", false).contains("P&amp;1"));
        assert!(get_snapshot_uri("P", true).contains("tr2:GetSnapshotUri"));
    }

    #[test]
    fn get_status_body_matches_fixture() {
        assert_eq!(
            get_status("Profile_1"),
            r#"<tptz:GetStatus xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl"><tptz:ProfileToken>Profile_1</tptz:ProfileToken></tptz:GetStatus>"#
        );
        assert!(get_status("a<b").contains("<tptz:ProfileToken>a&lt;b</tptz:ProfileToken>"));
    }

    #[test]
    fn ptz_bodies() {
        let m = continuous_move(
            "Profile_1",
            0.5,
            -2.0,
            Some(f32::NAN),
            Duration::from_secs(1),
        );
        assert!(m.contains(r#"<tt:PanTilt x="0.5" y="-1"/>"#), "{m}");
        assert!(m.contains(r#"<tt:Zoom x="0"/>"#), "{m}");
        assert!(m.contains("<tptz:Timeout>PT1S</tptz:Timeout>"));
        let s = stop("Profile_1", true);
        assert!(s.contains("<tptz:PanTilt>true</tptz:PanTilt>"));
        assert!(s.contains("<tptz:Zoom>true</tptz:Zoom>"));
        assert!(get_nodes().contains("<tptz:GetNodes "));
        assert!(get_presets("Profile_1").contains("<tptz:GetPresets "));
        let g = goto_preset("Profile_1", &"2".into());
        assert!(g.contains("<tptz:PresetToken>2</tptz:PresetToken>"));
        let sp = set_preset("Profile_1", Some("Gate & Door"));
        assert!(sp.contains("<tptz:SetPreset "));
        assert!(sp.contains("<tptz:PresetName>Gate &amp; Door</tptz:PresetName>"));
        assert!(!set_preset("Profile_1", None).contains("PresetName"));
        let rp = remove_preset("Profile_1", &"2".into());
        assert!(rp.contains("<tptz:RemovePreset "));
        assert!(rp.contains("<tptz:PresetToken>2</tptz:PresetToken>"));
    }

    #[test]
    fn ptz_bodies_without_zoom() {
        let m = continuous_move("Profile_1", 0.5, 0.0, None, Duration::from_secs(1));
        assert!(m.contains(r#"<tt:PanTilt x="0.5" y="0"/>"#), "{m}");
        assert!(!m.contains("Zoom"), "{m}");
        let s = stop("Profile_1", false);
        assert!(s.contains("<tptz:PanTilt>true</tptz:PanTilt>"));
        assert!(!s.contains("Zoom"), "{s}");
    }

    #[test]
    fn device_bodies() {
        assert!(get_system_date_and_time().contains("tds:GetSystemDateAndTime"));
        assert!(get_services().contains("<tds:IncludeCapability>false</tds:IncludeCapability>"));
    }
}
