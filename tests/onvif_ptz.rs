//! Owner: T14. Integration tests: onvif_ptz.
#![forbid(unsafe_code)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use camdeck_core::ids::{PresetId, PresetKey};
use camdeck_core::secret::{InMemorySecretStore, SecretString};
use camdeck_core::traits::{Device, DeviceSpec, Provider, PtzVelocity};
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

const PTZ_OK: &str = r#"<?xml version="1.0"?><env:Envelope xmlns:env="http://www.w3.org/2003/05/soap-envelope"><env:Body/></env:Envelope>"#;

/// A PTZ camera: clock, services, Media2 profiles, presets and the PTZ actions.
async fn ptz_device() -> (MockServer, Arc<dyn Device>, LanProvider) {
    let server = MockServer::start().await;
    let services = fixture("services.xml").replace("http://192.168.1.20", &server.uri());
    Mock::given(body_string_contains("ContinuousMove"))
        .respond_with(xml(PTZ_OK.into()).set_delay(Duration::from_millis(300)))
        .mount(&server)
        .await;
    let routes = [
        ("GetSystemDateAndTime", fixture("system_date_and_time.xml")),
        ("GetDeviceInformation", fixture("device_information.xml")),
        ("GetServices", services),
        ("GetProfiles", fixture("profiles_media2.xml")),
        ("GetStreamUri", fixture("stream_uri_userinfo.xml")),
        ("GetPresets", fixture("presets.xml")),
        ("Stop", PTZ_OK.into()),
        ("GotoPreset", PTZ_OK.into()),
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
    let caps = dev.probe().await.unwrap();
    assert!(caps.ptz.is_some_and(|p| p.continuous && p.presets));
    (server, dev, provider)
}

async fn ptz_actions(server: &MockServer) -> Vec<&'static str> {
    let reqs: Vec<Request> = server.received_requests().await.unwrap();
    reqs.iter()
        .filter_map(|r| {
            let b = String::from_utf8_lossy(&r.body);
            ["ContinuousMove", "Stop", "GotoPreset"]
                .into_iter()
                .find(|a| b.contains(&format!("<tptz:{a}")))
        })
        .collect()
}

#[tokio::test]
async fn stop_supersedes_queued_moves() {
    let (server, dev, _provider) = ptz_device().await;
    let ptz = dev.ptz().expect("PTZ capability");
    let right = PtzVelocity::clamped(0.5, 0.0, 0.0);

    let first = ptz.continuous_move(right, Duration::from_secs(1));
    // Futures are lazy: poll the first move while waiting, so it reaches the (slow)
    // device before more moves and a stop are queued behind it.
    let rest = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let second = ptz.continuous_move(right, Duration::from_secs(1));
        let third =
            ptz.continuous_move(PtzVelocity::clamped(0.0, 0.5, 0.0), Duration::from_secs(1));
        tokio::join!(second, third, ptz.stop())
    };
    let (a, (b, c, d)) = tokio::join!(first, rest);
    a.unwrap();
    b.unwrap();
    c.unwrap();
    d.unwrap();

    assert_eq!(ptz_actions(&server).await, ["ContinuousMove", "Stop"]);
}

#[tokio::test]
async fn goto_preset_sends_token() {
    let (server, dev, _provider) = ptz_device().await;
    let ptz = dev.ptz().expect("PTZ capability");

    let presets = ptz.presets().await.unwrap();
    assert!(!presets.is_empty());
    ptz.goto_preset(&PresetId::from("2")).await.unwrap();

    let reqs = server.received_requests().await.unwrap();
    let goto = reqs
        .iter()
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .find(|b| b.contains("<tptz:GotoPreset"))
        .expect("GotoPreset was sent");
    assert!(goto.contains("<tptz:PresetToken>2</tptz:PresetToken>"));
    assert!(goto.contains("<tptz:ProfileToken>Profile_1</tptz:ProfileToken>"));
}
