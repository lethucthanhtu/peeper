//! Push-to-talk wiring (ADR-0017): the backchannel probe of LAN tiles and the talk task.
//!
//! Both build a [`TalkTarget`] from the tile's own RTSP source, so talk uses the same URL,
//! user and secret (the stored one or the password typed for this session) as the video.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camdeck_core::caps::StreamId;
use camdeck_core::ids::DeviceId;
use camdeck_core::secret::SecretStore;
use camdeck_core::source::SourceDescriptor;
use camdeck_core::sync::lock;
use camdeck_core::traits::Device;
use camdeck_core::traits::SourceOpener;
use camdeck_media::talk::capture::{MicError, Microphone};
use camdeck_media::talk::session::{self, Probe, TalkError, TalkStatus, TalkTarget};

use super::runtime::Notifier;
use crate::state::Msg;
use crate::talk::{TalkFailure, TalkUpdate};

/// Backchannel probe result per LAN device: `true` when it offers PCMU or PCMA.
pub type TalkProbes = Arc<Mutex<HashMap<DeviceId, bool>>>;

/// Talk sessions that are alive, per device, with the number of the talk. The probe reads it
/// so it never opens a second RTSP session next to a talk (the camera allows few at once).
pub type TalkLive = Arc<Mutex<HashMap<DeviceId, u64>>>;

/// Marks talk `seq` of a device alive until it is dropped. A task that is aborted drops its
/// locals, so the mark goes away with the session. A newer talk on the same device is not
/// cleared by the drop of an older one.
pub(super) struct LiveGuard {
    live: TalkLive,
    id: DeviceId,
    seq: u64,
}

impl LiveGuard {
    pub(super) fn new(live: &TalkLive, id: DeviceId, seq: u64) -> LiveGuard {
        lock(live).insert(id.clone(), seq);
        LiveGuard {
            live: live.clone(),
            id,
            seq,
        }
    }
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        let mut live = lock(&self.live);
        if live.get(&self.id) == Some(&self.seq) {
            live.remove(&self.id);
        }
    }
}

/// Lets the tile's own connection go first; the probe is a second DESCRIBE.
const PROBE_DELAY: Duration = Duration::from_secs(3);

/// The talk target of an opener's RTSP source. Opens and closes one source session; no
/// network traffic for LAN devices.
pub(crate) async fn talk_target(
    opener: &dyn SourceOpener,
    store: Arc<dyn SecretStore>,
) -> Result<TalkTarget, TalkError> {
    let s = opener
        .open()
        .await
        .map_err(|e| TalkError::Rtsp(e.to_string()))?;
    let target = match &s.source {
        SourceDescriptor::Rtsp {
            url, auth, quirks, ..
        } => {
            let secret = match auth {
                Some(a) => camdeck_media::secret::resolve(store, a)
                    .await
                    .map_err(|e| match e {
                        camdeck_core::error::Error::Auth { .. } => TalkError::Auth,
                        other => TalkError::Rtsp(other.to_string()),
                    }),
                None => Ok(None),
            };
            secret.map(|secret| TalkTarget {
                url: url.as_url().clone(),
                username: auth.as_ref().and_then(|a| a.username.clone()),
                secret,
                lenient: quirks.lenient_sdp,
            })
        }
        _ => Err(TalkError::Unsupported),
    };
    opener.close(&s.id).await;
    target
}

/// Probes the backchannel of a LAN tile and records whether it can talk. Never starts while a
/// talk on the same device is alive; it waits for the talk to end. (A talk that starts during
/// the probe's own DESCRIBE is not stopped: that request is short.)
pub(super) async fn probe(
    id: DeviceId,
    opener: Arc<dyn SourceOpener>,
    store: Arc<dyn SecretStore>,
    probes: TalkProbes,
    live: TalkLive,
    n: Notifier,
) {
    tokio::time::sleep(PROBE_DELAY).await;
    while lock(&live).contains_key(&id) {
        tokio::time::sleep(PROBE_DELAY).await;
    }
    let result = match talk_target(&*opener, store).await {
        Ok(t) => session::probe(&t).await,
        Err(e) => Err(e),
    };
    let talk = match result {
        Ok(p) => {
            for b in &p.backchannels {
                for f in &b.formats {
                    tracing::info!(
                        payload = f.payload_type,
                        encoding = %f.encoding,
                        rate = f.clock_rate,
                        supported = f.codec().is_some(),
                        "backchannel offered"
                    );
                }
            }
            p.talk()
        }
        Err(e) => {
            tracing::debug!(error = %e, "backchannel probe failed");
            false
        }
    };
    let changed = lock(&probes).insert(id, talk) != Some(talk);
    if changed {
        (n.repaint)();
    }
}

/// The banner a talk error maps to; the classes differ in what the user can do about them.
pub(crate) fn failure(e: &TalkError) -> TalkFailure {
    match e {
        TalkError::Mic(MicError::Missing) => TalkFailure::MicMissing,
        TalkError::Mic(MicError::Denied) => TalkFailure::MicDenied,
        TalkError::Unsupported => TalkFailure::Unsupported,
        TalkError::Auth => TalkFailure::Auth,
        TalkError::Protocol(_) => TalkFailure::Protocol,
        TalkError::Reset(_) => TalkFailure::Reset,
        TalkError::Mic(MicError::Failed(_)) | TalkError::Rtsp(_) => TalkFailure::Failed,
    }
}

/// Talks to the tile's camera until aborted (dropping the session stops it) and reports
/// each status change as [`Msg::TalkUpdate`].
pub(super) async fn run(
    id: DeviceId,
    seq: u64,
    opener: Arc<dyn SourceOpener>,
    store: Arc<dyn SecretStore>,
    mic: Arc<dyn Microphone>,
    n: Notifier,
    _alive: LiveGuard,
) {
    let send = |up| n.send(Msg::TalkUpdate(id.clone(), seq, up));
    let target = match talk_target(&*opener, store).await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(error = %e, "talk failed");
            send(TalkUpdate::Failed(failure(&e)));
            return;
        }
    };
    let mut handle = session::start(target, mic);
    loop {
        match handle.changed().await {
            Some(TalkStatus::Connecting) => {}
            Some(TalkStatus::Talking) => send(TalkUpdate::Talking),
            Some(TalkStatus::Ended) | None => {
                send(TalkUpdate::Ended);
                return;
            }
            Some(TalkStatus::Failed(e)) => {
                tracing::warn!(error = %e, "talk failed");
                send(TalkUpdate::Failed(failure(&e)));
                return;
            }
        }
    }
}

/// The stream a tile talks over: the main stream carries the backchannel on every camera
/// seen so far.
pub(super) const TALK_STREAM: StreamId = StreamId::Main;

/// `camdeck --probe-talk`: the backchannel offer of one LAN camera. Read-only (DESCRIBE).
pub async fn probe_device(
    device: Arc<dyn Device>,
    store: Arc<dyn SecretStore>,
) -> Result<Probe, TalkError> {
    let opener = super::opener_for(device, TALK_STREAM);
    let target = talk_target(&*opener, store).await?;
    session::probe(&target).await
}

/// The probe result as plain lines for the console: formats and the verdict, never the URL
/// or credentials.
pub fn probe_report(name: &str, result: &Result<Probe, TalkError>) -> String {
    let mut out = format!("{name}: ");
    match result {
        Err(e) => out.push_str(&format!("probe failed: {e}\ntalk: no\n")),
        Ok(p) => {
            if p.backchannels.is_empty() {
                out.push_str("no backchannel offered\n");
            } else {
                out.push_str(&format!("{} backchannel track(s)\n", p.backchannels.len()));
            }
            for b in &p.backchannels {
                for f in &b.formats {
                    out.push_str(&format!(
                        "  track {} payload {} {}/{}/{} {}\n",
                        b.media_index,
                        f.payload_type,
                        f.encoding,
                        f.clock_rate,
                        f.channels,
                        if f.codec().is_some() {
                            "supported"
                        } else {
                            "unsupported"
                        }
                    ));
                }
            }
            match p.usable() {
                Some((_, c)) => out.push_str(&format!("talk: yes ({})\n", c.name())),
                None => out.push_str("talk: no\n"),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use camdeck_core::error::Error;
    use camdeck_core::ids::{CredentialRef, SessionId};
    use camdeck_core::secret::{AuthSecret, RtspAuth, SecretString};
    use camdeck_core::source::{QuirkSet, RtspUrl};
    use camdeck_core::traits::StreamSession;
    use futures::future::BoxFuture;
    use secrecy::ExposeSecret;

    use super::*;

    struct Fake {
        auth: Option<RtspAuth>,
        closed: Mutex<Vec<SessionId>>,
    }

    impl SourceOpener for Fake {
        fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
            Box::pin(async move {
                Ok(StreamSession {
                    id: SessionId::new("s1"),
                    source: SourceDescriptor::Rtsp {
                        url: RtspUrl::parse("rtsp://192.0.2.10:554/main").unwrap(),
                        auth: self.auth.clone(),
                        codec_hint: None,
                        quirks: QuirkSet { lenient_sdp: true },
                        expires_at: None,
                    },
                })
            })
        }

        fn close<'a>(&'a self, session: &'a SessionId) -> BoxFuture<'a, ()> {
            lock(&self.closed).push(session.clone());
            Box::pin(async {})
        }
    }

    fn store() -> Arc<dyn SecretStore> {
        Arc::new(camdeck_core::secret::InMemorySecretStore::new())
    }

    #[tokio::test]
    async fn target_uses_the_tile_source_and_closes_it() {
        let fake = Fake {
            auth: Some(RtspAuth {
                username: Some("admin".into()),
                secret: AuthSecret::Ephemeral(SecretString::from("fake-pass")),
            }),
            closed: Mutex::new(Vec::new()),
        };
        let t = talk_target(&fake, store()).await.unwrap();
        assert_eq!(t.url.as_str(), "rtsp://192.0.2.10:554/main");
        assert_eq!(t.username.as_deref(), Some("admin"));
        assert_eq!(t.secret.unwrap().expose_secret(), "fake-pass");
        assert!(t.lenient);
        assert_eq!(*lock(&fake.closed), vec![SessionId::new("s1")]);
    }

    #[tokio::test]
    async fn missing_cloud_secret_is_an_auth_failure() {
        let fake = Fake {
            auth: Some(RtspAuth {
                username: Some("admin".into()),
                secret: AuthSecret::Ref(CredentialRef::bridge("fake", "acc-1", "pass")),
            }),
            closed: Mutex::new(Vec::new()),
        };
        assert_eq!(
            talk_target(&fake, store()).await.unwrap_err(),
            TalkError::Auth
        );
        assert_eq!(lock(&fake.closed).len(), 1, "closed on error too");
    }

    /// Counts `open` calls and fails them, so a probe that runs never touches the network.
    #[derive(Default)]
    struct Refusing {
        opens: std::sync::atomic::AtomicUsize,
    }

    impl SourceOpener for Refusing {
        fn open(&self) -> BoxFuture<'_, Result<StreamSession, Error>> {
            self.opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { Err(Error::Auth { user_action: true }) })
        }

        fn close<'a>(&'a self, _: &'a SessionId) -> BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    fn opens(o: &Refusing) -> usize {
        o.opens.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[tokio::test(start_paused = true)]
    async fn probe_waits_while_a_talk_is_alive() {
        let id = DeviceId::lan("a");
        let live = TalkLive::default();
        let guard = LiveGuard::new(&live, id.clone(), 1);
        let opener = Arc::new(Refusing::default());
        let probes = TalkProbes::default();
        let (tx, _rx) = std::sync::mpsc::channel();
        let n = Notifier {
            tx,
            repaint: Arc::new(|| {}),
        };
        let task = tokio::spawn(probe(
            id.clone(),
            opener.clone(),
            store(),
            probes.clone(),
            live,
            n,
        ));
        tokio::time::sleep(PROBE_DELAY * 4).await;
        assert_eq!(opens(&opener), 0, "no DESCRIBE next to a talk");
        assert!(lock(&probes).is_empty());
        drop(guard);
        tokio::time::sleep(PROBE_DELAY + Duration::from_secs(1)).await;
        assert_eq!(opens(&opener), 1, "probes once the talk is gone");
        task.await.unwrap();
        assert_eq!(lock(&probes).get(&id), Some(&false));
    }

    #[test]
    fn an_older_talk_does_not_clear_the_mark_of_a_newer_one() {
        let id = DeviceId::lan("a");
        let live = TalkLive::default();
        let old = LiveGuard::new(&live, id.clone(), 1);
        let new = LiveGuard::new(&live, id.clone(), 2);
        drop(old);
        assert_eq!(lock(&live).get(&id), Some(&2));
        drop(new);
        assert!(lock(&live).is_empty());
    }

    #[test]
    fn errors_map_to_user_failures() {
        assert_eq!(
            failure(&TalkError::Mic(MicError::Denied)),
            TalkFailure::MicDenied
        );
        assert_eq!(
            failure(&TalkError::Mic(MicError::Missing)),
            TalkFailure::MicMissing
        );
        assert_eq!(failure(&TalkError::Unsupported), TalkFailure::Unsupported);
        assert_eq!(failure(&TalkError::Auth), TalkFailure::Auth);
        assert_eq!(
            failure(&TalkError::Rtsp("reset".into())),
            TalkFailure::Failed
        );
    }

    #[test]
    fn framing_error_maps_to_protocol_failure() {
        assert_eq!(
            failure(&TalkError::Protocol("RTSP framing error".into())),
            TalkFailure::Protocol
        );
    }

    #[test]
    fn reset_maps_to_reset_failure() {
        assert_eq!(
            failure(&TalkError::Reset("os error 10054".into())),
            TalkFailure::Reset
        );
    }

    #[test]
    fn report_lists_formats_and_verdict_without_secrets() {
        use camdeck_media::talk::sdp::{Backchannel, Format};
        let p = Probe {
            backchannels: vec![Backchannel {
                media_index: 2,
                formats: vec![
                    Format {
                        payload_type: 0,
                        encoding: "PCMU".into(),
                        clock_rate: 8000,
                        channels: 1,
                    },
                    Format {
                        payload_type: 97,
                        encoding: "MPEG4-GENERIC".into(),
                        clock_rate: 16000,
                        channels: 1,
                    },
                ],
            }],
        };
        let r = probe_report("Gate", &Ok(p));
        assert!(r.contains("payload 0 PCMU/8000/1 supported"), "{r}");
        assert!(
            r.contains("payload 97 MPEG4-GENERIC/16000/1 unsupported"),
            "{r}"
        );
        assert!(r.ends_with("talk: yes (PCMU)\n"), "{r}");
        let none = probe_report(
            "Gate",
            &Ok(Probe {
                backchannels: vec![],
            }),
        );
        assert!(none.contains("no backchannel offered") && none.ends_with("talk: no\n"));
        let err = probe_report("Gate", &Err(TalkError::Auth));
        assert!(err.ends_with("talk: no\n"));
        assert!(!err.contains("rtsp://"));
    }
}
