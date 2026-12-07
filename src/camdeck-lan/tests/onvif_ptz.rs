//! ONVIF PTZ preset integration tests (wiremock).
//!
//! Verifies `set_preset`, `remove_preset`, and that `rename_preset` returns
//! `Error::NotSupported` without sending any SOAP request (avoiding accidental
//! position overwrite via ONVIF `SetPreset`).

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
#![forbid(unsafe_code)]

use std::sync::Arc;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::{PresetId, PresetKey};
use camdeck_core::secret::InMemorySecretStore;
use camdeck_core::traits::{DeviceSpec, Ptz};
use camdeck_lan::device::LanDevice;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn soap_ok(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_string(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope"><s:Body>{body}</s:Body></s:Envelope>"#
    ))
}

fn lan_device(server: &MockServer) -> LanDevice {
    let addr = server.address();
    let spec = DeviceSpec {
        name: "Test cam".into(),
        host: addr.ip().to_string(),
        rtsp_port: 554,
        onvif_port: addr.port(),
        username: None,
        preset: PresetKey::from("generic"),
        main_path: None,
        sub_path: None,
        secret: None,
    };
    LanDevice::new("test-ptz", spec, Arc::new(InMemorySecretStore::new())).unwrap()
}

async fn mount_onvif_services_and_profiles(server: &MockServer) {
    let base = server.uri();
    Mock::given(method("POST"))
        .and(path("/onvif/device_service"))
        .and(body_string_contains("GetSystemDateAndTime"))
        .respond_with(soap_ok(
            r#"<tds:GetSystemDateAndTimeResponse xmlns:tds="http://www.onvif.org/ver10/device/wsdl"/>"#,
        ))
        .mount(server)
        .await;

    Mock::given(method("POST"))
        .and(path("/onvif/device_service"))
        .and(body_string_contains("GetServices"))
        .respond_with(soap_ok(&format!(
            concat!(
                r#"<tds:GetServicesResponse xmlns:tds="http://www.onvif.org/ver10/device/wsdl">"#,
                "<tds:Service><tds:Namespace>http://www.onvif.org/ver10/media/wsdl</tds:Namespace>",
                "<tds:XAddr>{base}/onvif/media_service</tds:XAddr></tds:Service>",
                "<tds:Service><tds:Namespace>http://www.onvif.org/ver20/ptz/wsdl</tds:Namespace>",
                "<tds:XAddr>{base}/onvif/ptz_service</tds:XAddr></tds:Service>",
                "</tds:GetServicesResponse>"
            ),
            base = base,
        )))
        .mount(server)
        .await;

    Mock::given(method("POST"))
        .and(path("/onvif/media_service"))
        .and(body_string_contains("GetProfiles"))
        .respond_with(soap_ok(concat!(
            r#"<trt:GetProfilesResponse xmlns:trt="http://www.onvif.org/ver10/media/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema">"#,
            r#"<trt:Profiles token="Profile_1"><tt:PTZConfiguration token="PTZ_1"/></trt:Profiles>"#,
            "</trt:GetProfilesResponse>"
        )))
        .mount(server)
        .await;
}

#[tokio::test]
async fn set_preset_sends_preset_name_and_parses_preset_id() {
    let server = MockServer::start().await;
    mount_onvif_services_and_profiles(&server).await;

    Mock::given(method("POST"))
        .and(path("/onvif/ptz_service"))
        .and(body_string_contains("SetPreset"))
        .and(body_string_contains(
            "<tptz:ProfileToken>Profile_1</tptz:ProfileToken>",
        ))
        .and(body_string_contains(
            "<tptz:PresetName>Front gate</tptz:PresetName>",
        ))
        .respond_with(soap_ok(
            r#"<tptz:SetPresetResponse xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl"><tptz:PresetToken>42</tptz:PresetToken></tptz:SetPresetResponse>"#,
        ))
        .expect(1)
        .mount(&server)
        .await;

    let dev = lan_device(&server);
    let id = Ptz::set_preset(&dev, Some("Front gate")).await.unwrap();
    assert_eq!(id, PresetId::from("42"));
}

#[tokio::test]
async fn remove_preset_sends_remove_preset_with_token() {
    let server = MockServer::start().await;
    mount_onvif_services_and_profiles(&server).await;

    Mock::given(method("POST"))
        .and(path("/onvif/ptz_service"))
        .and(body_string_contains("<tptz:RemovePreset"))
        .and(body_string_contains(
            "<tptz:ProfileToken>Profile_1</tptz:ProfileToken>",
        ))
        .and(body_string_contains(
            "<tptz:PresetToken>42</tptz:PresetToken>",
        ))
        .respond_with(soap_ok(
            r#"<tptz:RemovePresetResponse xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl"/>"#,
        ))
        .expect(1)
        .mount(&server)
        .await;

    let dev = lan_device(&server);
    Ptz::remove_preset(&dev, &PresetId::from("42"))
        .await
        .unwrap();
}

#[tokio::test]
async fn rename_preset_returns_not_supported_without_sending_soap() {
    let server = MockServer::start().await;
    let dev = lan_device(&server);

    let err = Ptz::rename_preset(&dev, &PresetId::from("42"), "Side door")
        .await
        .unwrap_err();
    assert_eq!(
        err,
        Error::NotSupported {
            capability: CapabilityKind::Ptz,
        }
    );
    let reqs = server.received_requests().await.expect("requests recorded");
    assert!(
        reqs.is_empty(),
        "rename_preset must not send any SOAP request (got {} requests)",
        reqs.len()
    );
}
