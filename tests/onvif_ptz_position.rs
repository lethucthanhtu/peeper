//! Integration tests: onvif_ptz_position.
#![forbid(unsafe_code)]

use std::sync::Arc;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::PresetKey;
use camdeck_core::secret::{InMemorySecretStore, SecretString};
use camdeck_core::traits::{Device, DeviceSpec, Provider, PtzPosition};
use camdeck_lan::provider::LanProvider;
use wiremock::matchers::{body_string_contains, method};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn fixture(name: &str) -> String {
    let path = format!("{}/fixtures/onvif/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).expect("fixture exists")
}

fn xml(body: String) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "application/soap+xml; charset=utf-8")
        .set_body_string(body)
}

const PAN_TILT_NODE: &str = r#"<env:Envelope xmlns:env="http://www.w3.org/2003/05/soap-envelope" xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema"><env:Body><tptz:GetNodesResponse><tptz:PTZNode token="n0"><tt:SupportedPTZSpaces><tt:ContinuousPanTiltVelocitySpace><tt:URI>http://www.onvif.org/ver10/tptz/PanTiltSpaces/VelocityGenericSpace</tt:URI></tt:ContinuousPanTiltVelocitySpace></tt:SupportedPTZSpaces></tptz:PTZNode></tptz:GetNodesResponse></env:Body></env:Envelope>"#;

/// A PTZ camera whose `GetStatus` answers `status` (a fixture name) once the mocks added by
/// `extra` have been used up.
async fn ptz_device(
    status: &str,
    extra: impl FnOnce(&MockServer) -> Vec<Mock>,
) -> (MockServer, Arc<dyn Device>, LanProvider) {
    let server = MockServer::start().await;
    for mock in extra(&server) {
        mock.mount(&server).await;
    }
    let services = fixture("services.xml").replace("http://192.168.1.20", &server.uri());
    let routes = [
        ("GetSystemDateAndTime", fixture("system_date_and_time.xml")),
        ("GetDeviceInformation", fixture("device_information.xml")),
        ("GetServices", services),
        ("GetProfiles", fixture("profiles_media2.xml")),
        ("GetStreamUri", fixture("stream_uri_userinfo.xml")),
        ("GetPresets", fixture("presets.xml")),
        ("GetNodes", PAN_TILT_NODE.into()),
        ("GetStatus", fixture(status)),
    ];
    for (action, response) in routes {
        Mock::given(method("POST"))
            .and(body_string_contains(action))
            .respond_with(xml(response))
            .mount(&server)
            .await;
    }
    let provider = LanProvider::new(Arc::new(InMemorySecretStore::new()), None);
    let dev = provider
        .add_device(DeviceSpec {
            name: "PTZ".into(),
            host: "127.0.0.1".into(),
            rtsp_port: 554,
            onvif_port: server.address().port(),
            username: Some("admin".into()),
            preset: PresetKey::from("ezviz-h8c"),
            main_path: None,
            sub_path: None,
            secret: Some(SecretString::from("FAKE-CODE-123")),
        })
        .await
        .unwrap();
    dev.probe().await.unwrap();
    (server, dev, provider)
}

async fn status_requests(server: &MockServer) -> usize {
    let reqs: Vec<Request> = server.received_requests().await.unwrap();
    reqs.iter()
        .filter(|r| String::from_utf8_lossy(&r.body).contains("<tptz:GetStatus"))
        .count()
}

fn no_extra(_: &MockServer) -> Vec<Mock> {
    Vec::new()
}

#[tokio::test]
async fn position_reads_get_status() {
    let (server, dev, _provider) = ptz_device("status.xml", no_extra).await;
    let ptz = dev.ptz().expect("PTZ capability");

    let expected = PtzPosition {
        pan: 0.25,
        tilt: -0.5,
        zoom: Some(0.75),
    };
    assert_eq!(ptz.position().await.unwrap(), expected);
    assert_eq!(ptz.position().await.unwrap(), expected);

    let reqs: Vec<Request> = server.received_requests().await.unwrap();
    let status = reqs
        .iter()
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .find(|b| b.contains("<tptz:GetStatus"))
        .expect("GetStatus was sent");
    assert!(status.contains("<tptz:ProfileToken>Profile_1</tptz:ProfileToken>"));
}

#[tokio::test]
async fn presets_carry_their_ptz_position() {
    let (_server, dev, _provider) = ptz_device("status.xml", no_extra).await;
    let presets = dev.ptz().expect("PTZ capability").presets().await.unwrap();

    assert_eq!(
        presets[0].position,
        Some(PtzPosition {
            pan: 0.1,
            tilt: -0.2,
            zoom: None
        })
    );
    assert_eq!(presets[1].position, None);
}

#[tokio::test]
async fn faulting_get_status_is_cached_as_no_position() {
    let (server, dev, _provider) = ptz_device("fault_action_not_supported.xml", no_extra).await;
    let ptz = dev.ptz().expect("PTZ capability");

    for _ in 0..3 {
        assert!(matches!(
            ptz.position().await,
            Err(Error::NotSupported {
                capability: CapabilityKind::Ptz
            })
        ));
    }
    assert_eq!(status_requests(&server).await, 1);
}

#[tokio::test]
async fn constant_zero_position_is_cached_as_no_position() {
    let (server, dev, _provider) = ptz_device("status_zero.xml", no_extra).await;
    let ptz = dev.ptz().expect("PTZ capability");

    for _ in 0..3 {
        assert!(matches!(
            ptz.position().await,
            Err(Error::NotSupported { .. })
        ));
    }
    assert_eq!(status_requests(&server).await, 1);
}

#[tokio::test]
async fn transient_failure_is_not_cached() {
    let (server, dev, _provider) = ptz_device("status.xml", |_| {
        vec![
            Mock::given(body_string_contains("GetStatus"))
                .respond_with(ResponseTemplate::new(503))
                .up_to_n_times(1),
        ]
    })
    .await;
    let ptz = dev.ptz().expect("PTZ capability");

    assert!(matches!(ptz.position().await, Err(Error::Offline { .. })));
    assert_eq!(ptz.position().await.unwrap().pan, 0.25);
    assert_eq!(status_requests(&server).await, 2);
}
