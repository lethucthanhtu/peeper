//! Owner: T14. Integration tests: onvif_device.
#![forbid(unsafe_code)]

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use camdeck_core::caps::{CapabilityKind, StreamId};
use camdeck_core::error::Error;
use camdeck_core::ids::{CredentialRef, DeviceId, PresetKey};
use camdeck_core::secret::{AuthSecret, InMemorySecretStore, SecretStore, SecretString};
use camdeck_core::source::SourceDescriptor;
use camdeck_core::traits::{BoxFuture, Device, DeviceSpec, Provider, ProviderEvent};
use camdeck_lan::device::LanDevice;
use camdeck_lan::onvif::{DEFAULT_TIMEOUT, OnvifClient, SecretSource};
use camdeck_lan::provider::LanProvider;
use secrecy::ExposeSecret;
use url::Url;
use wiremock::matchers::{body_string_contains, header_exists, method};
use wiremock::{Match, Mock, MockServer, Request, ResponseTemplate};

const SECRET: &str = "FAKE-CODE-123";

fn fixture(name: &str) -> String {
    let path = format!("{}/fixtures/onvif/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).expect("fixture exists")
}

fn xml(body: String) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "application/soap+xml; charset=utf-8")
        .set_body_string(body)
}

fn secret_source() -> SecretSource {
    Arc::new(|| -> BoxFuture<'static, _> { Box::pin(async { Ok(SecretString::from(SECRET)) }) })
}

fn device_url(server: &MockServer) -> Url {
    Url::parse(&format!("{}/onvif/device_service", server.uri())).unwrap()
}

fn client(server: &MockServer) -> OnvifClient {
    OnvifClient::new(
        device_url(server),
        Some("admin".into()),
        secret_source(),
        DEFAULT_TIMEOUT,
    )
    .unwrap()
}

/// Matches requests that carry no `Authorization` header.
struct NoAuthorization;

impl Match for NoAuthorization {
    fn matches(&self, request: &Request) -> bool {
        !request.headers.contains_key("authorization")
    }
}

fn body(r: &Request) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

fn port(server: &MockServer) -> u16 {
    server.address().port()
}

fn spec(host: &str, onvif_port: u16, preset: &str, secret: Option<&str>) -> DeviceSpec {
    DeviceSpec {
        name: "Cổng trước".into(),
        host: host.into(),
        rtsp_port: 554,
        onvif_port,
        username: Some("admin".into()),
        preset: PresetKey::from(preset),
        main_path: None,
        sub_path: None,
        secret: secret.map(SecretString::from),
    }
}

/// Mounts a well-behaved ONVIF device: clock, services, Media2 profiles and stream URIs.
async fn mount_device(server: &MockServer, profiles: String) {
    let services = fixture("services.xml").replace("http://192.168.1.20", &server.uri());
    let routes = [
        ("GetSystemDateAndTime", fixture("system_date_and_time.xml")),
        ("GetDeviceInformation", fixture("device_information.xml")),
        ("GetServices", services),
        ("GetProfiles", profiles),
        ("GetStreamUri", fixture("stream_uri_userinfo.xml")),
    ];
    for (action, response) in routes {
        Mock::given(method("POST"))
            .and(body_string_contains(action))
            .respond_with(xml(response))
            .mount(server)
            .await;
    }
}

fn single_profile() -> String {
    let full = fixture("profiles_media2.xml");
    let start = full.find(r#"<tr2:Profiles token="Profile_2""#).unwrap();
    let end = full.rfind("</tr2:Profiles>").unwrap() + "</tr2:Profiles>".len();
    format!("{}{}", &full[..start], &full[end..])
}

fn uuid_of(id: &DeviceId) -> &str {
    id.as_str().strip_prefix("lan:").unwrap()
}

#[tokio::test]
async fn usernametoken_then_digest_fallback() {
    let server = MockServer::start().await;
    Mock::given(body_string_contains("GetSystemDateAndTime"))
        .respond_with(xml(fixture("system_date_and_time.xml")))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(body_string_contains("UsernameToken"))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(2)
        .mount(&server)
        .await;
    Mock::given(header_exists("authorization"))
        .respond_with(xml(fixture("device_information.xml")))
        .with_priority(3)
        .mount(&server)
        .await;
    Mock::given(NoAuthorization)
        .respond_with(ResponseTemplate::new(401).insert_header(
            "www-authenticate",
            r#"Digest realm="onvif", qop="auth", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#,
        ))
        .with_priority(4)
        .mount(&server)
        .await;

    let c = client(&server);
    let first = c.get_device_information().await.unwrap();
    assert!(!first.manufacturer.is_empty());
    c.get_device_information().await.unwrap();

    let reqs: Vec<Request> = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| !body(r).contains("GetSystemDateAndTime"))
        .collect();
    let with_token = reqs.iter().filter(|r| body(r).contains("UsernameToken"));
    assert_eq!(
        with_token.count(),
        1,
        "UsernameToken is tried once, then digest is remembered"
    );
    let digest = |r: &Request| {
        r.headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("Digest "))
    };
    assert_eq!(reqs.iter().filter(|r| digest(r)).count(), 2);
    assert!(digest(reqs.last().unwrap()));
    for r in &reqs {
        assert!(!body(r).contains(SECRET));
        assert!(!format!("{:?}", r.headers).contains(SECRET));
    }
}

#[tokio::test]
async fn media2_stream_uri_preferred_and_userinfo_stripped() {
    let server = MockServer::start().await;
    mount_device(&server, fixture("profiles_media2.xml")).await;
    let c = client(&server);

    let services = c.services().await.unwrap();
    assert!(services.media2.is_some());
    let profiles = c.profiles().await.unwrap();
    assert_eq!(profiles.len(), 2);
    let (url, user) = c.stream_uri(&profiles[0].token).await.unwrap();

    assert!(!url.as_url().as_str().contains('@'));
    assert!(!url.as_url().as_str().contains(SECRET));
    assert_eq!(user.as_deref(), Some("admin"));
    let reqs = server.received_requests().await.unwrap();
    let uri_req = reqs
        .iter()
        .find(|r| body(r).contains("GetStreamUri"))
        .unwrap();
    assert!(body(uri_req).contains("tr2:GetStreamUri"));
    assert!(reqs.iter().any(|r| body(r).contains("tr2:GetProfiles")));
}

#[tokio::test]
async fn falls_back_to_preset_when_onvif_down() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let store = Arc::new(InMemorySecretStore::new());
    let provider = LanProvider::new(store, None);
    let dev = provider
        .add_device(spec("127.0.0.1", port(&server), "ezviz-h8c", Some(SECRET)))
        .await
        .unwrap();

    let session = dev.live().unwrap().open(StreamId::Sub).await.unwrap();
    let SourceDescriptor::Rtsp {
        url, auth, quirks, ..
    } = session.source
    else {
        panic!("expected an RTSP source");
    };
    assert_eq!(url.as_url().path(), "/Streaming/Channels/102");
    assert_eq!(url.as_url().host_str(), Some("127.0.0.1"));
    assert_eq!(url.as_url().port(), Some(554));
    assert!(quirks.lenient_sdp);
    let auth = auth.unwrap();
    assert_eq!(auth.username.as_deref(), Some("admin"));
    match auth.secret {
        AuthSecret::Ref(r) => assert_eq!(r, CredentialRef::lan(uuid_of(dev.id()))),
        AuthSecret::Ephemeral(_) => panic!("secret must be a store reference"),
    }
}

#[tokio::test]
async fn soap_fault_ptz_means_no_ptz_capability() {
    let server = MockServer::start().await;
    Mock::given(body_string_contains("GetPresets"))
        .respond_with(
            ResponseTemplate::new(500)
                .insert_header("content-type", "application/soap+xml")
                .set_body_string(fixture("fault_action_not_supported.xml")),
        )
        .mount(&server)
        .await;
    let snapshot = format!(
        r#"<?xml version="1.0"?><env:Envelope xmlns:env="http://www.w3.org/2003/05/soap-envelope" xmlns:tt="http://www.onvif.org/ver10/schema" xmlns:tr2="http://www.onvif.org/ver20/media/wsdl"><env:Body><tr2:GetSnapshotUriResponse><tr2:Uri>{}/snap.jpg?a=1&amp;b=2</tr2:Uri></tr2:GetSnapshotUriResponse></env:Body></env:Envelope>"#,
        server.uri()
    );
    Mock::given(body_string_contains("GetSnapshotUri"))
        .respond_with(xml(snapshot))
        .mount(&server)
        .await;
    mount_device(&server, fixture("profiles_media2.xml")).await;

    let provider = LanProvider::new(Arc::new(InMemorySecretStore::new()), None);
    let dev = provider
        .add_device(spec("127.0.0.1", port(&server), "ezviz-h8c", Some(SECRET)))
        .await
        .unwrap();
    let caps = dev.probe().await.unwrap();

    let ptz = caps.ptz.expect("PTZ service and PTZ config are present");
    assert!(ptz.continuous);
    assert!(!ptz.presets, "a GetPresets fault means no presets");
    assert!(caps.snapshot.is_some_and(|s| s.device_side));
    let streams = caps.live.unwrap().streams;
    assert_eq!(streams.len(), 2);
    assert!(caps.probed_at.is_some());
    assert_eq!(
        dev.info().manufacturer.as_deref().map(str::is_empty),
        Some(false)
    );
}

#[tokio::test]
async fn slow_device_times_out_without_blocking_another() {
    let slow = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(xml(fixture("device_information.xml")).set_delay(Duration::from_secs(30)))
        .mount(&slow)
        .await;
    let fast = MockServer::start().await;
    mount_device(&fast, fixture("profiles_media2.xml")).await;

    let a = client(&slow);
    let b = client(&fast);
    let started = Instant::now();
    let slow_call = tokio::spawn(async move {
        let r = a.get_device_information().await;
        (r, started.elapsed())
    });
    let r = b.get_device_information().await;
    let fast_elapsed = started.elapsed();
    assert!(r.is_ok());
    assert!(fast_elapsed < Duration::from_secs(1), "{fast_elapsed:?}");

    let (r, slow_elapsed) = slow_call.await.unwrap();
    assert_eq!(r.unwrap_err(), Error::Timeout);
    assert!(slow_elapsed < Duration::from_secs(6), "{slow_elapsed:?}");
}

#[tokio::test]
async fn https_xaddr_not_supported() {
    let r = OnvifClient::new(
        Url::parse("https://192.168.1.20/onvif/device_service").unwrap(),
        Some("admin".into()),
        secret_source(),
        DEFAULT_TIMEOUT,
    );
    assert!(matches!(
        r.err(),
        Some(Error::NotSupported {
            capability: CapabilityKind::Live
        })
    ));
}

#[tokio::test]
async fn update_host_keeps_id_and_secret() {
    let store = Arc::new(InMemorySecretStore::new());
    let provider = LanProvider::new(store.clone(), None);
    let mut s = spec("192.168.1.20", 80, "ezviz-h8c", Some(SECRET));
    // An explicit path needs no ONVIF round trip, so the test never touches the network.
    s.main_path = Some("/Streaming/Channels/101".into());
    let dev = provider.add_device(s.clone()).await.unwrap();
    let id = dev.id().clone();

    s.host = "192.168.1.21".into();
    s.secret = None;
    provider.update_device(&id, s).await.unwrap();

    let devices = provider.devices().await.unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].id(), &id);
    let stored = store.get(&CredentialRef::lan(uuid_of(&id))).unwrap();
    assert_eq!(stored.expose_secret(), SECRET);

    let session = devices[0]
        .live()
        .unwrap()
        .open(StreamId::Main)
        .await
        .unwrap();
    let SourceDescriptor::Rtsp { url, .. } = session.source else {
        panic!("expected an RTSP source");
    };
    assert_eq!(url.as_url().host_str(), Some("192.168.1.21"));
    assert_eq!(url.as_url().path(), "/Streaming/Channels/101");
}

#[tokio::test]
async fn add_device_when_store_unavailable_marks_needs_secret() {
    let store = Arc::new(InMemorySecretStore::new());
    store.set_unavailable(true);
    let provider = LanProvider::new(store, None);
    let mut rx = provider.subscribe();

    let dev = provider
        .add_device(spec("192.168.1.20", 80, "ezviz-h8c", Some(SECRET)))
        .await
        .unwrap();

    let id = dev.id().clone();
    let mut updated = false;
    while let Ok(ev) = rx.try_recv() {
        updated |= ev == ProviderEvent::DeviceUpdated(id.clone());
    }
    assert!(updated, "DeviceUpdated is broadcast");
    let config = provider.configs().into_iter().find(|c| c.id == id).unwrap();
    assert!(config.needs_secret);
    assert!(config.spec.secret.is_none());
}

#[tokio::test]
async fn time_sync_failure_uses_zero_offset() {
    let server = MockServer::start().await;
    Mock::given(body_string_contains("GetSystemDateAndTime"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(body_string_contains("GetDeviceInformation"))
        .respond_with(xml(fixture("device_information.xml")))
        .mount(&server)
        .await;

    client(&server).get_device_information().await.unwrap();

    let reqs = server.received_requests().await.unwrap();
    let info = reqs
        .iter()
        .map(body)
        .find(|b| b.contains("GetDeviceInformation"))
        .unwrap();
    assert!(info.contains("UsernameToken"));
    let created = info
        .split("<wsu:Created>")
        .nth(1)
        .and_then(|s| s.split("</wsu:Created>").next())
        .unwrap();
    let created =
        time::OffsetDateTime::parse(created, &time::format_description::well_known::Rfc3339)
            .unwrap();
    let skew = (time::OffsetDateTime::from(SystemTime::now()) - created).abs();
    assert!(
        skew < time::Duration::minutes(2),
        "Created uses local time: {skew}"
    );
}

#[tokio::test]
async fn single_profile_means_no_sub() {
    let server = MockServer::start().await;
    mount_device(&server, single_profile()).await;
    let provider = LanProvider::new(Arc::new(InMemorySecretStore::new()), None);
    let dev = provider
        .add_device(spec("127.0.0.1", port(&server), "generic", Some(SECRET)))
        .await
        .unwrap();

    let caps = dev.probe().await.unwrap();
    let streams = caps.live.unwrap().streams;
    assert!(
        streams.iter().all(|s| s.id != StreamId::Sub),
        "no Sub stream"
    );
    assert!(streams.iter().any(|s| s.id == StreamId::Main));

    let live = dev.live().unwrap();
    assert!(live.open(StreamId::Main).await.is_ok());
    assert!(matches!(
        live.open(StreamId::Sub).await.unwrap_err(),
        Error::NotSupported {
            capability: CapabilityKind::Live
        }
    ));
}

// ---- T-PTZ: PTZ detection on the EZVIZ H8c ----------------------------------------------

/// Collects formatted log lines so a test can check the WARN lines of a probe.
#[derive(Clone, Default)]
struct LogBuf(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl LogBuf {
    /// Captures WARN and above on this thread until the guard drops (the tests run on a
    /// current-thread runtime, so the probe logs here).
    fn capture(&self) -> tracing::subscriber::DefaultGuard {
        let buf = self.clone();
        let sub = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_ansi(false)
            .with_writer(move || buf.clone())
            .finish();
        tracing::subscriber::set_default(sub)
    }

    fn warn_lines(&self) -> Vec<String> {
        String::from_utf8_lossy(&self.0.lock().unwrap())
            .lines()
            .filter(|l| l.contains("WARN"))
            .map(str::to_owned)
            .collect()
    }
}

/// Mounts an H8c-shaped device: the real GetServices reply (its XAddrs name another host,
/// which the client rebases), Media2 profiles and presets.
async fn mount_h8c(server: &MockServer, profiles: String) {
    let routes = [
        ("GetSystemDateAndTime", fixture("system_date_and_time.xml")),
        ("GetDeviceInformation", fixture("device_information.xml")),
        ("GetServices", fixture("services_ezviz_h8c.xml")),
        ("GetProfiles", profiles),
        ("GetStreamUri", fixture("stream_uri_media2.xml")),
        ("GetPresets", fixture("presets.xml")),
    ];
    for (action, response) in routes {
        Mock::given(method("POST"))
            .and(body_string_contains(action))
            .respond_with(xml(response))
            .mount(server)
            .await;
    }
}

async fn h8c_device(server: &MockServer) -> (LanProvider, Arc<LanDevice>) {
    let provider = LanProvider::new(Arc::new(InMemorySecretStore::new()), None);
    let dev = provider
        .add_device(spec("127.0.0.1", port(server), "ezviz-h8c", Some(SECRET)))
        .await
        .unwrap();
    let lan = provider.device(dev.id()).expect("device is loaded");
    (provider, lan)
}

fn assert_no_url_or_secret(lines: &[String]) {
    for l in lines {
        assert!(
            !l.contains("127.0.0.1") && !l.contains("http://"),
            "URL in log: {l}"
        );
        assert!(!l.contains(SECRET), "secret in log");
    }
}

#[tokio::test]
async fn ezviz_h8c_services_reply_gives_ptz_after_probe() {
    let server = MockServer::start().await;
    mount_h8c(&server, fixture("profiles_media2.xml")).await;
    let (_provider, dev) = h8c_device(&server).await;
    assert!(dev.capabilities().ptz.is_none(), "unknown before a probe");
    assert!(dev.ptz().is_none());

    let logs = LogBuf::default();
    let _guard = logs.capture();
    let caps = dev.probe().await.unwrap();

    let ptz = caps.ptz.expect("H8c GetServices lists the PTZ service");
    assert!(ptz.continuous);
    assert!(ptz.presets);
    assert!(dev.capabilities().ptz.is_some(), "the probe result is kept");
    assert!(dev.ptz().is_some());
    assert!(!dev.ptz_probe_failed());
    let reqs = server.received_requests().await.unwrap();
    assert!(
        reqs.iter()
            .any(|r| r.url.path() == "/onvif/PTZ" && body(r).contains("GetPresets")),
        "PTZ calls go to the rebased PTZ XAddr"
    );
    // Only the snapshot step fails here (no GetSnapshotUri route).
    let lines = logs.warn_lines();
    assert!(lines.iter().all(|l| l.contains("snapshot")), "{lines:?}");
    assert_no_url_or_secret(&lines);
}

#[tokio::test]
async fn lan_probe_fills_serial() {
    let server = MockServer::start().await;
    mount_h8c(&server, fixture("profiles_media2.xml")).await;
    let (_provider, dev) = h8c_device(&server).await;
    assert_eq!(dev.info().serial, None, "unknown before a probe");

    dev.probe().await.unwrap();

    assert_eq!(dev.info().serial.as_deref(), Some("FAKE-SERIAL-0001"));
}

#[tokio::test]
async fn failed_profiles_step_flags_ptz_probe_and_warns_once() {
    let server = MockServer::start().await;
    Mock::given(body_string_contains("GetProfiles"))
        .respond_with(ResponseTemplate::new(400))
        .with_priority(1)
        .mount(&server)
        .await;
    mount_h8c(&server, fixture("profiles_media2.xml")).await;
    let (_provider, dev) = h8c_device(&server).await;

    let logs = LogBuf::default();
    let _guard = logs.capture();
    let caps = dev.probe().await.unwrap();

    assert!(caps.ptz.is_none());
    assert!(dev.ptz_probe_failed());
    let lines = logs.warn_lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("step=\"profiles\""), "{lines:?}");
    assert!(lines[0].contains("HTTP 400"), "{lines:?}");
    assert_no_url_or_secret(&lines);
}

#[tokio::test]
async fn rejected_probe_flags_ptz_probe_and_warns_once() {
    let server = MockServer::start().await;
    Mock::given(body_string_contains("GetSystemDateAndTime"))
        .respond_with(xml(fixture("system_date_and_time.xml")))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(2)
        .mount(&server)
        .await;
    let (_provider, dev) = h8c_device(&server).await;

    let logs = LogBuf::default();
    let _guard = logs.capture();
    let err = dev.probe().await.unwrap_err();

    assert!(matches!(err, Error::Auth { .. }), "{err:?}");
    assert!(dev.ptz_probe_failed());
    assert!(dev.capabilities().ptz.is_none());
    let lines = logs.warn_lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("capability probe failed"), "{lines:?}");
    assert_no_url_or_secret(&lines);
}

#[tokio::test]
async fn ptz_service_without_ptz_profile_is_flagged() {
    let server = MockServer::start().await;
    let profiles: String = fixture("profiles_media2.xml")
        .lines()
        .filter(|l| !l.contains("<tr2:PTZ"))
        .collect::<Vec<_>>()
        .join("\n");
    mount_h8c(&server, profiles).await;
    let (_provider, dev) = h8c_device(&server).await;

    let logs = LogBuf::default();
    let _guard = logs.capture();
    let caps = dev.probe().await.unwrap();

    assert!(caps.ptz.is_none());
    assert!(dev.ptz_probe_failed());
    let lines = logs.warn_lines();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("no profile has a PTZ configuration")),
        "{lines:?}"
    );
}

/// Regression (T-PTZ): the app never probed LAN cameras, so their PTZ controls never
/// appeared. Starting a tile must probe the camera and then load its presets.
#[test]
fn starting_a_lan_tile_probes_ptz_and_loads_presets() {
    use camdeck_app::state::{AppState, Effect, Msg};
    use camdeck_app::ui::TileSource;
    use camdeck_app::wiring::{Runtime, apply};
    use camdeck_config::model::{CameraConfig, Config};
    use camdeck_config::paths::DataDir;
    use camdeck_config::store::ConfigStore;
    use camdeck_core::ids::ProviderId;

    let tokio = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let server = tokio.block_on(async {
        let server = MockServer::start().await;
        mount_h8c(&server, fixture("profiles_media2.xml")).await;
        server
    });
    let home = tempfile::tempdir().unwrap();
    let dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let lan = Arc::new(LanProvider::new(store.clone(), None));
    let mut rt = Runtime::new(
        tokio.handle().clone(),
        Arc::new(ConfigStore::new(dir.clone())),
        store,
        lan,
        home.path().join("bridges"),
    );
    let id = DeviceId::lan("h8c-1");
    let mut cam = CameraConfig::new(
        id.clone(),
        "H8c",
        ProviderId::new("lan"),
        PresetKey::new("ezviz-h8c"),
        "127.0.0.1",
    );
    cam.onvif_port = port(&server);
    cam.rtsp_port = 9; // nothing listens: the stream fails, the probe still runs
    let config = Config {
        camera: vec![cam],
        ..Config::default()
    };
    let state = AppState::new(&dir, &config, Default::default());
    rt.sync_lan(&state);
    assert!(rt.tiles.capabilities(&id).is_none(), "no tile yet");

    apply(Effect::StartTile(id.clone()), &state, &mut rt);
    let deadline = Instant::now() + Duration::from_secs(10);
    let presets = loop {
        let loaded = rt.drain_msgs().into_iter().find_map(|m| match m {
            Msg::PresetsLoaded(d, list) if d == id => Some(list),
            _ => None,
        });
        if let Some(list) = loaded {
            break list;
        }
        assert!(
            Instant::now() < deadline,
            "presets never loaded after the probe"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(!presets.is_empty());
    let ptz = rt.tiles.capabilities(&id).and_then(|c| c.ptz);
    assert!(ptz.is_some_and(|p| p.continuous && p.presets), "{ptz:?}");
    assert!(!rt.tiles.ptz_probe_failed(&id));
    rt.tiles.stop(&id);
}
