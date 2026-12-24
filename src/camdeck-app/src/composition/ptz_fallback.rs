//! Sends a tile's PTZ command and, when the camera rejects ONVIF PTZ, moves the tile's PTZ
//! to the cloud twin of the camera for the rest of the session.

use std::sync::Arc;

use camdeck_core::error::Error;
use camdeck_core::ids::DeviceId;
use camdeck_lan::device::LanDevice;

#[cfg(test)]
use super::fetch_named_presets;
use super::runtime::Notifier;
use super::tile_route::{preset_device_of, preset_names_of, ptz_device_of};
use super::tiles::TileDevice;
use super::{CloudDevices, PTZ_TIMEOUT, fetch_named_presets_tracked};
use crate::i18n;
use crate::ptz_failure::PtzFailReason;
use crate::state::{Msg, PtzCmd};

/// Longest fault code and reason written to the log.
const MAX_LOG_CHARS: usize = 160;
const MAX_CODE_CHARS: usize = 40;

/// What a PTZ command needs to fall back to the cloud twin of LAN tile `id`.
pub(super) struct PtzFallback {
    pub(super) id: DeviceId,
    pub(super) lan: Arc<LanDevice>,
    pub(super) tile: Arc<TileDevice>,
    pub(super) cloud: CloudDevices,
    pub(super) n: Notifier,
}

/// Sends `cmd` to `dev`. When the camera itself rejects a move or stop (a SOAP fault or a
/// reply it should not give, not a network or login failure), the LAN PTZ is marked failed
/// for the session, the route turns to the cloud twin, and the command is sent there once.
/// A preset is not retried: preset ids differ between the camera and the cloud. A preset goto
/// that does not reach the camera is reported to tile `id` with [`Msg::PtzGotoFailed`].
/// A failure is reported with [`Msg::PtzFailed`]. A success is reported with [`Msg::PtzOk`]
/// only when `recovering` (the camera was failing when the command was sent), so a held move
/// does not post a message per command while all is well.
pub(super) async fn ptz(
    id: DeviceId,
    dev: Arc<TileDevice>,
    cmd: PtzCmd,
    n: Notifier,
    fallback: Option<PtzFallback>,
    recovering: bool,
) {
    let sent = send(&dev, &cmd).await;
    if let PtzCmd::Goto(preset) = &cmd
        && !matches!(sent, Some(Ok(())))
    {
        n.send(Msg::PtzGotoFailed(id.clone(), preset.clone()));
    }
    let outcome = match sent {
        Some(Ok(())) => Ok(()),
        // The camera could not be reached at all.
        None => Err(PtzFailReason::Unreachable),
        Some(Err(e)) => {
            let route = if fallback.is_some() { "lan" } else { "direct" };
            warn_failed("PTZ command failed", &e, route);
            match fallback {
                Some(fb) if camera_rejected(&e) && retries_on_cloud(&cmd) => {
                    through_cloud(fb, &cmd, &e).await
                }
                _ => Err(PtzFailReason::of(&e)),
            }
        }
    };
    match outcome {
        Ok(()) if recovering => n.send(Msg::PtzOk(id)),
        Ok(()) => {}
        Err(reason) => n.send(Msg::PtzFailed(id, cmd, reason)),
    }
}

/// Only a move or stop is sent to the cloud twin: points and presets differ between the
/// camera and the cloud.
fn retries_on_cloud(cmd: &PtzCmd) -> bool {
    matches!(cmd, PtzCmd::Move(_) | PtzCmd::Stop)
}

/// The camera rejected ONVIF PTZ with `rejected`: the LAN PTZ is marked failed, `cmd` is sent
/// to the cloud twin once, and the presets are read from the cloud from now on.
async fn through_cloud(
    fb: PtzFallback,
    cmd: &PtzCmd,
    rejected: &Error,
) -> Result<(), PtzFailReason> {
    fb.lan.mark_ptz_runtime_failed();
    let twin = ptz_device_of(&fb.lan, &fb.tile, &fb.cloud);
    if Arc::ptr_eq(&twin, &fb.tile) {
        tracing::warn!("the camera rejected ONVIF PTZ and no cloud device matches its serial");
        (fb.n.repaint)();
        return Err(PtzFailReason::of(rejected));
    }
    tracing::info!("the camera rejected ONVIF PTZ; PTZ goes through the cloud from now on");
    let outcome = match send(&twin, cmd).await {
        Some(Ok(())) => Ok(()),
        Some(Err(e)) => {
            warn_failed("PTZ command failed", &e, "cloud");
            Err(PtzFailReason::of(&e))
        }
        None => Err(PtzFailReason::Unreachable),
    };
    // The PTZ hint, and the presets if the cloud device has them, now come from the cloud.
    let names = preset_names_of(&fb.lan, &fb.tile, &fb.cloud);
    let dev = preset_device_of(&fb.lan, &fb.tile, &fb.cloud);
    match fetch_named_presets_tracked(dev, names).await {
        Some((list, cloud_named)) => {
            fb.n.send(Msg::PresetsLoaded(fb.id.clone(), list));
            fb.n.send(Msg::PresetCloudNames(fb.id, cloud_named));
        }
        None => (fb.n.repaint)(),
    }
    outcome
}

/// `None` when the device cannot be reached or has no PTZ.
async fn send(dev: &TileDevice, cmd: &PtzCmd) -> Option<Result<(), Error>> {
    let dev = dev.get().await.ok()?;
    let p = dev.ptz()?;
    Some(match cmd {
        PtzCmd::Move(v) => p.continuous_move(*v, PTZ_TIMEOUT).await,
        PtzCmd::Stop => p.stop().await,
        PtzCmd::Point { x, y } => p.point(*x, *y).await,
        PtzCmd::Goto(preset) => p.goto_preset(preset).await,
        PtzCmd::SavePreset(_) | PtzCmd::RenamePreset { .. } | PtzCmd::DeletePreset(_) => {
            return None;
        }
    })
}

/// The camera answered but refused the command; another route may still work.
fn camera_rejected(e: &Error) -> bool {
    matches!(
        e,
        Error::Vendor { .. } | Error::NotSupported { .. } | Error::Protocol(_)
    )
}

/// Logs a failed PTZ step with the vendor fault code and reason, cleaned for the log.
pub(super) fn warn_failed(what: &'static str, e: &Error, route: &'static str) {
    let (code, reason) = fault_detail(e);
    tracing::warn!(
        error = i18n::error_kind(e),
        code = %code,
        reason = %reason,
        route,
        "{what}"
    );
}

/// The fault code and reason of `e`, with addresses and serials replaced.
fn fault_detail(e: &Error) -> (String, String) {
    match e {
        Error::Vendor { code, message } => (
            log_safe(code, MAX_CODE_CHARS),
            log_safe(message, MAX_LOG_CHARS),
        ),
        Error::Protocol(m) => (String::new(), log_safe(m, MAX_LOG_CHARS)),
        _ => (String::new(), String::new()),
    }
}

/// `text` cut to `max` characters, with every word that may be a URL, address, account or
/// serial number replaced by `[…]`.
fn log_safe(text: &str, max: usize) -> String {
    text.split_whitespace()
        .map(|w| if sensitive(w) { "[…]" } else { w })
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

fn sensitive(word: &str) -> bool {
    let digits = word.chars().filter(char::is_ascii_digit).count();
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    word.contains("://")
        || word.contains('@')
        || word.contains('\\')
        || (word.matches('.').count() >= 3 && digits >= 4)
        || word.matches(':').count() >= 2
        || (digits > 0 && letters > 0 && digits + letters >= 8)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    use camdeck_core::caps::{Capabilities, DeviceInfo, PtzCaps};
    use camdeck_core::ids::{PresetId, PresetKey};
    use camdeck_core::secret::{InMemorySecretStore, SecretString};
    use camdeck_core::sync::lock;
    use camdeck_core::traits::{BoxFuture, Device, DeviceSpec, Preset, Provider, Ptz, PtzVelocity};
    use camdeck_lan::provider::LanProvider;
    use wiremock::matchers::{body_string_contains, method};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::super::tiles::Tiles;
    use super::*;
    use crate::ports::tile_source::TileSource;

    const SERIAL: &str = "FAKE-SERIAL-0001";

    fn fixture(name: &str) -> String {
        let path = format!(
            "{}/../../tests/fixtures/onvif/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read_to_string(path).expect("fixture exists")
    }

    fn xml(status: u16, body: String) -> ResponseTemplate {
        ResponseTemplate::new(status)
            .insert_header("content-type", "application/soap+xml; charset=utf-8")
            .set_body_string(body)
    }

    /// A fault whose reason carries an address and the serial, which must not reach the log.
    fn invalid_arg_fault() -> String {
        format!(
            r#"<env:Envelope xmlns:env="http://www.w3.org/2003/05/soap-envelope" xmlns:ter="http://www.onvif.org/ver10/error"><env:Body><env:Fault>
<env:Code><env:Value>env:Sender</env:Value><env:Subcode><env:Value>ter:InvalidArgVal</env:Value><env:Subcode><env:Value>ter:NoEntity</env:Value></env:Subcode></env:Subcode></env:Code>
<env:Reason><env:Text xml:lang="en">Bad velocity at http://192.168.1.20/onvif/PTZ for {SERIAL}</env:Text></env:Reason>
</env:Fault></env:Body></env:Envelope>"#
        )
    }

    const PAN_TILT_NODE: &str = r#"<env:Envelope xmlns:env="http://www.w3.org/2003/05/soap-envelope" xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema"><env:Body><tptz:GetNodesResponse><tptz:PTZNode token="n0"><tt:SupportedPTZSpaces><tt:ContinuousPanTiltVelocitySpace><tt:URI>http://www.onvif.org/ver10/tptz/PanTiltSpaces/VelocityGenericSpace</tt:URI></tt:ContinuousPanTiltVelocitySpace></tt:SupportedPTZSpaces></tptz:PTZNode></tptz:GetNodesResponse></env:Body></env:Envelope>"#;

    /// An H8c whose ONVIF PTZ service exists but faults on every move and stop.
    async fn mount_rejecting_h8c(server: &MockServer) {
        let routes = [
            ("GetSystemDateAndTime", fixture("system_date_and_time.xml")),
            ("GetDeviceInformation", fixture("device_information.xml")),
            ("GetServices", fixture("services_ezviz_h8c.xml")),
            ("GetProfiles", fixture("profiles_media2.xml")),
            ("GetStreamUri", fixture("stream_uri_media2.xml")),
            ("GetPresets", fixture("presets.xml")),
            ("GetNodes", PAN_TILT_NODE.to_owned()),
        ];
        for (action, response) in routes {
            Mock::given(method("POST"))
                .and(body_string_contains(action))
                .respond_with(xml(200, response))
                .mount(server)
                .await;
        }
        for action in ["ContinuousMove", "tptz:Stop"] {
            Mock::given(method("POST"))
                .and(body_string_contains(action))
                .respond_with(xml(400, invalid_arg_fault()))
                .mount(server)
                .await;
        }
    }

    /// The EZVIZ cloud twin of the camera; records every command it gets.
    struct CloudTwin {
        id: DeviceId,
        cmds: Mutex<Vec<&'static str>>,
        points: Mutex<Vec<(f32, f32)>>,
        /// The real EZVIZ cloud API reports no presets.
        presets: bool,
        tap_to_point: bool,
        /// The EZVIZ cloud lists preset names without the gated preset writes.
        preset_names: bool,
    }

    fn twin(presets: bool) -> Arc<CloudTwin> {
        twin_with(presets, true)
    }

    fn twin_with(presets: bool, tap_to_point: bool) -> Arc<CloudTwin> {
        Arc::new(CloudTwin {
            id: DeviceId::new("bridge:ezviz:fake-twin"),
            cmds: Mutex::new(Vec::new()),
            points: Mutex::new(Vec::new()),
            presets,
            tap_to_point,
            preset_names: false,
        })
    }

    impl Device for CloudTwin {
        fn id(&self) -> &DeviceId {
            &self.id
        }
        fn info(&self) -> DeviceInfo {
            DeviceInfo {
                name: "H8c".into(),
                manufacturer: None,
                model: None,
                firmware: None,
                serial: Some(SERIAL.into()),
                online: true,
                wifi_signal: None,
            }
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                ptz: Some(PtzCaps {
                    continuous: true,
                    presets: self.presets,
                    tap_to_point: self.tap_to_point,
                    preset_names: self.preset_names,
                    ..PtzCaps::default()
                }),
                ..Capabilities::default()
            }
        }
        fn probe(&self) -> BoxFuture<'_, Result<Capabilities, Error>> {
            Box::pin(async move { Ok(self.capabilities()) })
        }
        fn ptz(&self) -> Option<&dyn Ptz> {
            Some(self)
        }
    }

    impl Ptz for CloudTwin {
        fn continuous_move(
            &self,
            _v: PtzVelocity,
            _timeout: std::time::Duration,
        ) -> BoxFuture<'_, Result<(), Error>> {
            lock(&self.cmds).push("move");
            Box::pin(async { Ok(()) })
        }
        fn stop(&self) -> BoxFuture<'_, Result<(), Error>> {
            lock(&self.cmds).push("stop");
            Box::pin(async { Ok(()) })
        }
        fn presets(&self) -> BoxFuture<'_, Result<Vec<Preset>, Error>> {
            Box::pin(async {
                Ok(vec![
                    Preset {
                        id: PresetId::new("cloud-1"),
                        name: "Cổng".into(),
                        position: None,
                    },
                    Preset {
                        id: PresetId::new("3"),
                        name: "Porch".into(),
                        position: None,
                    },
                ])
            })
        }
        fn goto_preset<'a>(&'a self, _id: &'a PresetId) -> BoxFuture<'a, Result<(), Error>> {
            Box::pin(async { Ok(()) })
        }
        fn point(&self, x: f32, y: f32) -> BoxFuture<'_, Result<(), Error>> {
            lock(&self.points).push((x, y));
            Box::pin(async { Ok(()) })
        }
    }

    #[derive(Clone, Default)]
    struct LogBuf(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for LogBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            lock(&self.0).extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn notifier() -> (Notifier, mpsc::Receiver<Msg>) {
        let (tx, rx) = mpsc::channel();
        let repaint: camdeck_core::frame::RepaintFn = Arc::new(|| {});
        (Notifier { tx, repaint }, rx)
    }

    fn requests_with(reqs: &[wiremock::Request], action: &str) -> usize {
        reqs.iter()
            .filter(|r| String::from_utf8_lossy(&r.body).contains(action))
            .count()
    }

    /// A tile for the rejecting H8c whose cloud twin is `twin`.
    async fn rejecting_h8c_tile(
        server: &MockServer,
        twin: &Arc<CloudTwin>,
    ) -> (Tiles, DeviceId, Arc<LanDevice>) {
        let provider = LanProvider::new(Arc::new(InMemorySecretStore::new()), None);
        let added = provider
            .add_device(DeviceSpec {
                name: "H8c".into(),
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
            .expect("device added");
        let id = added.id().clone();
        let lan = provider.device(&id).expect("device is loaded");
        lan.probe().await.expect("probe");
        assert!(
            lan.capabilities().ptz.is_some(),
            "the probe finds ONVIF PTZ"
        );

        let mut tiles = Tiles::default();
        let lan_dyn: Arc<dyn Device> = lan.clone();
        tiles.devices.insert(id.clone(), TileDevice::ready(lan_dyn));
        tiles.lan.insert(id.clone(), lan.clone());
        tiles
            .cloud
            .set("ezviz", vec![twin.clone() as Arc<dyn Device>]);
        (tiles, id, lan)
    }

    /// Regression (V2): the H8c answers ONVIF PTZ with a SOAP fault, but its probe passed,
    /// so every command kept going to the camera and the cloud twin was never used.
    #[test]
    fn rejected_onvif_move_lands_on_cloud_twin_and_stop_follows() {
        let logs = LogBuf::default();
        let writer = logs.clone();
        let sub = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(sub);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");

        rt.block_on(async {
            let server = MockServer::start().await;
            mount_rejecting_h8c(&server).await;
            let twin = twin(true);
            let (mut tiles, id, lan) = rejecting_h8c_tile(&server, &twin).await;
            assert!(!tiles.ptz_via_cloud(&id), "ONVIF PTZ is used first");
            let (n, msgs) = notifier();

            let mv = PtzCmd::Move(PtzVelocity {
                pan: 0.5,
                tilt: 0.0,
                zoom: 0.0,
            });
            let dev = tiles.ptz_target(&id, &mv).expect("target");
            let fb = tiles.ptz_fallback(&id, &dev, n.clone());
            assert!(fb.is_some(), "a command to the camera can fall back");
            ptz(id.clone(), dev, mv.clone(), n.clone(), fb, true).await;
            assert_eq!(
                *lock(&twin.cmds),
                vec!["move"],
                "the move is retried on the twin"
            );
            assert!(lan.ptz_runtime_failed());
            assert!(tiles.ptz_via_cloud(&id), "the hint shows PTZ via the cloud");
            assert!(
                tiles.capabilities(&id).and_then(|c| c.ptz).is_some(),
                "the tile keeps its PTZ controls"
            );
            let loaded = msgs.try_recv().ok().and_then(|m| match m {
                Msg::PresetsLoaded(d, list) if d == id => Some(list),
                _ => None,
            });
            assert_eq!(
                loaded.map(|l| l[0].id.clone()),
                Some(PresetId::new("cloud-1")),
                "the presets now come from the twin"
            );

            let rest: Vec<Msg> = msgs.try_iter().collect();
            assert!(
                rest.iter().any(|m| matches!(m, Msg::PtzOk(d) if *d == id)),
                "the move the twin took counts as worked: {rest:?}"
            );

            // A held key repeats the move, then releases with a stop: both go to the twin.
            let dev = tiles.ptz_target(&id, &mv).expect("target");
            assert!(tiles.ptz_fallback(&id, &dev, n.clone()).is_none());
            ptz(id.clone(), dev, mv, n.clone(), None, false).await;
            let dev = tiles.ptz_target(&id, &PtzCmd::Stop).expect("target");
            let fb = tiles.ptz_fallback(&id, &dev, n.clone());
            ptz(id.clone(), dev, PtzCmd::Stop, n.clone(), fb, false).await;
            assert_eq!(*lock(&twin.cmds), vec!["move", "move", "stop"]);

            let reqs = server.received_requests().await.expect("requests");
            assert_eq!(requests_with(&reqs, "ContinuousMove"), 1);
            assert_eq!(
                requests_with(&reqs, "tptz:Stop"),
                0,
                "no stop to the camera"
            );
            let moves: Vec<_> = reqs
                .iter()
                .map(|r| String::from_utf8_lossy(&r.body).into_owned())
                .filter(|b| b.contains("ContinuousMove"))
                .collect();
            assert!(!moves[0].contains("Zoom"), "a pan-tilt node gets no Zoom");
        });

        let text = String::from_utf8_lossy(&lock(&logs.0)).into_owned();
        let failed: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("PTZ command failed"))
            .collect();
        assert_eq!(failed.len(), 1, "{text}");
        assert!(failed[0].contains("code=NoEntity"), "{}", failed[0]);
        assert!(failed[0].contains("reason=Bad velocity"), "{}", failed[0]);
        assert!(failed[0].contains("route=\"lan\"") || failed[0].contains("route=lan"));
        for l in text.lines() {
            assert!(
                !l.contains("http://") && !l.contains("192.168."),
                "URL in log: {l}"
            );
            assert!(!l.contains("127.0.0.1"), "address in log: {l}");
            assert!(!l.contains(SERIAL), "serial in log: {l}");
            assert!(!l.contains("FAKE-CODE-123"), "secret in log");
        }
    }

    #[test]
    fn network_failures_do_not_fall_back() {
        assert!(camera_rejected(&Error::Vendor {
            code: "InvalidArgVal".into(),
            message: String::new(),
        }));
        assert!(camera_rejected(&Error::Protocol("HTTP 400".into())));
        assert!(!camera_rejected(&Error::Timeout));
        assert!(!camera_rejected(&Error::Offline { device: None }));
        assert!(!camera_rejected(&Error::Auth { user_action: true }));
    }

    #[test]
    fn log_safe_drops_addresses_and_serials() {
        let cleaned = log_safe(
            "Error at http://10.0.0.5/onvif for admin@cam 192.168.1.20:80 BC1234567 fe80::1 ok",
            160,
        );
        assert_eq!(cleaned, "Error at […] for […] […] […] […] ok");
        assert_eq!(log_safe(&"a ".repeat(200), 160).chars().count(), 160);
        assert_eq!(log_safe("InvalidArgVal", 40), "InvalidArgVal");
    }

    /// Regression (UI bug 2): after the H8c rejected an ONVIF move, the tile's PTZ caps came
    /// from the EZVIZ twin, which has no presets on the real cloud API, so the presets
    /// dropdown vanished. The camera's own presets stay, and a preset goes to the camera.
    #[test]
    fn presets_stay_on_the_camera_when_the_cloud_twin_has_none() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(async {
            let server = MockServer::start().await;
            mount_rejecting_h8c(&server).await;
            let twin = twin(false);
            let (mut tiles, id, lan) = rejecting_h8c_tile(&server, &twin).await;
            let (n, _msgs) = notifier();
            let mv = PtzCmd::Move(PtzVelocity {
                pan: 0.5,
                tilt: 0.0,
                zoom: 0.0,
            });
            let dev = tiles.ptz_target(&id, &mv).expect("target");
            let fb = tiles.ptz_fallback(&id, &dev, n.clone());
            ptz(id.clone(), dev, mv, n, fb, false).await;
            assert!(lan.ptz_runtime_failed());
            assert!(tiles.ptz_via_cloud(&id), "moves go through the cloud");

            let caps = tiles.capabilities(&id).and_then(|c| c.ptz);
            assert!(
                caps.is_some_and(|p| p.presets),
                "the presets stay: {caps:?}"
            );
            let own = tiles.devices.get(&id).cloned().expect("tile");
            let goto = PtzCmd::Goto(PresetId::new("1"));
            let dev = tiles.ptz_target(&id, &goto).expect("target");
            assert!(Arc::ptr_eq(&dev, &own), "a preset goes to the camera");
            let fetch = tiles.preset_device(&id).expect("device");
            assert!(
                Arc::ptr_eq(&fetch, &own),
                "presets are read from the camera"
            );
        });
    }

    /// Q-13: the H8c reports preset 3 over ONVIF with a blank name; the EZVIZ cloud twin,
    /// which lists names but has no preset writes, names index 3. The tile shows the cloud
    /// name, keeps the names the camera reports, and the presets still go to the camera.
    #[test]
    fn lan_tile_borrows_blank_preset_names_from_its_cloud_twin() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(async {
            let server = MockServer::start().await;
            mount_rejecting_h8c(&server).await;
            let names_twin = Arc::new(CloudTwin {
                preset_names: true,
                ..Arc::into_inner(twin_with(false, false)).expect("sole owner")
            });
            let (tiles, id, _lan) = rejecting_h8c_tile(&server, &names_twin).await;
            let own = tiles.devices.get(&id).cloned().expect("tile");
            let dev = tiles.preset_device(&id).expect("device");
            assert!(Arc::ptr_eq(&dev, &own), "presets are read from the camera");
            let names = tiles.preset_names(&id);
            assert!(names.is_some(), "the serial-matched twin lends names");
            let list = fetch_named_presets(dev, names).await.expect("presets");
            let got: Vec<(&str, &str)> = list
                .iter()
                .map(|p| (p.id.as_str(), p.name.as_str()))
                .collect();
            assert_eq!(
                got,
                [("1", "Cổng trước"), ("2", "Garage & yard"), ("3", "Porch")]
            );
            assert!(
                lock(&names_twin.cmds).is_empty(),
                "nothing is sent to the twin"
            );

            // Without the twin in the cloud list, nothing is borrowed.
            tiles.cloud.set("ezviz", vec![]);
            assert!(tiles.preset_names(&id).is_none(), "no twin, no names");
        });
    }

    #[test]
    fn lan_tile_borrows_tap_to_point_from_cloud_twin_without_displacing_onvif() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(async {
            let server = MockServer::start().await;
            mount_rejecting_h8c(&server).await;

            // Twin with tap_to_point = true (EZVIZ): LAN tile keeps ONVIF for arrows,
            // advertises tap_to_point, and routes PtzCmd::Point to the cloud twin.
            let ezviz_twin = twin_with(false, true);
            let (mut tiles, id, lan) = rejecting_h8c_tile(&server, &ezviz_twin).await;
            assert!(!tiles.ptz_via_cloud(&id), "ONVIF arrows remain active");
            assert!(
                tiles
                    .capabilities(&id)
                    .and_then(|c| c.ptz)
                    .is_some_and(|p| p.continuous && p.tap_to_point)
            );
            let cmd = PtzCmd::Point { x: 0.25, y: 0.75 };
            let target = tiles.ptz_target(&id, &cmd).expect("cloud point target");
            let (n, _msgs) = notifier();
            assert!(tiles.ptz_fallback(&id, &target, n.clone()).is_none());
            ptz(id.clone(), target, cmd, n, None, false).await;
            assert_eq!(*lock(&ezviz_twin.points), vec![(0.25, 0.75)]);
            assert!(!lan.ptz_runtime_failed());

            // Twin with tap_to_point = false (Imou): tap_to_point stays false and no target.
            let imou_twin = twin_with(true, false);
            let (mut tiles2, id2, _) = rejecting_h8c_tile(&server, &imou_twin).await;
            assert!(
                !tiles2
                    .capabilities(&id2)
                    .and_then(|c| c.ptz)
                    .is_some_and(|p| p.tap_to_point)
            );
            assert!(
                tiles2
                    .ptz_target(&id2, &PtzCmd::Point { x: 0.5, y: 0.5 })
                    .is_none()
            );
        });
    }
}
