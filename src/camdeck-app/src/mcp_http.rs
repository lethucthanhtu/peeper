//! Peeper's MCP server over HTTP (ADR-0047): the token, and the loopback listener run inside
//! `peeper.exe`.
//!
//! While "Allow AI agents" is on, [`HttpHost`] serves Streamable HTTP on `127.0.0.1:<port>` with
//! [`peeper_mcp::http::serve`]. The port is bound exclusively, so no other program can share it.
//! The server runs on its own small runtime (two threads, named `peeper-mcp-http`), so busy
//! agents cannot starve the camera streams, and a panic while serving one request ends only that
//! request. Calls reach the app through [`crate::mcp::Mcp::connector`], so the Allow and Control
//! switches apply to every request. The token lives only in the Credential Manager
//! ([`SecretStore`]) and in memory, and is never logged.

use std::net::{Ipv4Addr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camdeck_core::frame::RepaintFn;
use camdeck_core::ids::CredentialRef;
use camdeck_core::secret::{SecretError, SecretStore};
use camdeck_core::sync::lock;
use peeper_mcp::http::Log;
use peeper_mcp::{Connector, Link};
use secrecy::{ExposeSecret as _, SecretString};
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

/// Credential Manager entry of the token: `camdeck/mcp/http-token`.
pub const TOKEN_REF: &str = "mcp/http-token";
/// The ports Peeper picks from (the dynamic range).
pub const FIRST_PORT: u16 = 49152;
const PORT_COUNT: u32 = 65536 - FIRST_PORT as u32;
/// Marks a token, so secret scanners can find a leak.
pub const TOKEN_PREFIX: &str = "pmcp_";
/// Worker threads of the server's own runtime.
const WORKERS: usize = 2;
/// How long a stop waits for the old listener to close, so its port can be bound again.
const STOP_WAIT: Duration = Duration::from_secs(2);

/// What the panel says about the HTTP server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HttpStatus {
    /// Not wanted: "Allow AI agents" is off.
    #[default]
    Off,
    Running,
    /// Another program holds the port; the user can pick a new one.
    PortBusy,
    /// The server could not start.
    Failed,
    /// The Credential Manager would not give or keep the token.
    NoToken,
}

/// A fresh token: `pmcp_` and 256 random bits as base64url.
pub fn new_token() -> Result<SecretString, SecretError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| SecretError::Unavailable("no random numbers".to_owned()))?;
    Ok(SecretString::from(format!(
        "{TOKEN_PREFIX}{}",
        URL_SAFE_NO_PAD.encode(bytes)
    )))
}

fn token_ref() -> CredentialRef {
    CredentialRef::new(TOKEN_REF)
}

/// The stored token, made on first use. A stored value that is not a token of ours is replaced.
pub fn ensure_token(store: &dyn SecretStore) -> Result<SecretString, SecretError> {
    match store.get(&token_ref()) {
        Ok(token)
            if token.expose_secret().starts_with(TOKEN_PREFIX)
                && token.expose_secret().len() >= 32 =>
        {
            Ok(token)
        }
        Ok(_) | Err(SecretError::NotFound) => regenerate_token(store),
        Err(e) => Err(e),
    }
}

/// The stored token if there is one of ours; never makes one, so the running server and the
/// token shown or copied cannot disagree.
pub fn stored_token(store: &dyn SecretStore) -> Result<SecretString, SecretError> {
    match store.get(&token_ref()) {
        Ok(token) if token.expose_secret().starts_with(TOKEN_PREFIX) => Ok(token),
        Ok(_) => Err(SecretError::NotFound),
        Err(e) => Err(e),
    }
}

/// Replaces the stored token; the old one stops working once the server restarts.
pub fn regenerate_token(store: &dyn SecretStore) -> Result<SecretString, SecretError> {
    let token = new_token()?;
    store.set(&token_ref(), &token)?;
    Ok(token)
}

/// A random port from the dynamic range that nobody listens on right now (best effort), never
/// `not`.
pub fn random_port(not: u16) -> u16 {
    let mut pick = FIRST_PORT;
    for _ in 0..32 {
        let mut bytes = [0u8; 4];
        if getrandom::fill(&mut bytes).is_err() {
            break;
        }
        pick = FIRST_PORT + (u32::from_le_bytes(bytes) % PORT_COUNT) as u16;
        if pick != not && TcpListener::bind((Ipv4Addr::LOCALHOST, pick)).is_ok() {
            return pick;
        }
    }
    pick
}

/// What the server needs from the app.
pub struct HostConfig {
    pub store: Arc<dyn SecretStore>,
    pub repaint: RepaintFn,
    /// Opens a connection to the app side; see [`crate::mcp::Mcp::connector`].
    pub connector: Connector,
    /// Where the server's fixed, value-free lines go.
    pub log: Log,
}

/// A log that writes the server's lines to Peeper's log.
pub fn tracing_log() -> Log {
    Arc::new(|line| tracing::info!("MCP {line}"))
}

type Status = Arc<Mutex<HttpStatus>>;

/// One start of the server on `port`, or the record that it could not start there.
struct Run {
    port: u16,
    serving: Option<Serving>,
}

struct Serving {
    cancel: CancellationToken,
    /// Disconnects when the server task has ended (finished or aborted) and dropped its listener.
    ended: mpsc::Receiver<()>,
    task: tokio::task::JoinHandle<()>,
}

/// Keeps the HTTP server running while wanted. [`HttpHost::sync`] is cheap to call often.
#[derive(Default)]
pub struct HttpHost {
    config: Mutex<Option<Arc<HostConfig>>>,
    /// Made on the first start and kept until the host is dropped.
    runtime: Mutex<Option<Runtime>>,
    run: Mutex<Option<Run>>,
    status: Status,
    generation: AtomicU64,
    /// The token could not be read or saved: stay stopped until the switch is turned off.
    held: AtomicBool,
}

impl HttpHost {
    /// Remembers what the server needs. Nothing starts until [`HttpHost::sync`] wants it.
    pub fn configure(&self, config: HostConfig) {
        *lock(&self.config) = Some(Arc::new(config));
    }

    pub fn status(&self) -> HttpStatus {
        *lock(&self.status)
    }

    /// How many times the token was replaced.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Brings the server in line with `want`: `Some(port)` serves on that port, `None` stops it
    /// and drops every connection. A port that could not be opened is not tried again until the
    /// port changes or `want` goes `None` and back.
    pub fn sync(&self, want: Option<u16>) {
        let mut run = lock(&self.run);
        let Some(port) = want else {
            Self::stop(&mut run);
            self.held.store(false, Ordering::Relaxed);
            self.set(HttpStatus::Off);
            return;
        };
        if self.held.load(Ordering::Relaxed) || run.as_ref().is_some_and(|r| r.port == port) {
            return;
        }
        Self::stop(&mut run);
        let Some(config) = lock(&self.config).clone() else {
            return;
        };
        let Ok(token) = ensure_token(config.store.as_ref()) else {
            tracing::warn!("the MCP HTTP token could not be read or saved");
            self.held.store(true, Ordering::Relaxed);
            self.set(HttpStatus::NoToken);
            return;
        };
        let (serving, status) = self.start(&config, port, token);
        *run = Some(Run { port, serving });
        self.set(status);
    }

    /// Makes a new token and stops the server, so the old token is dead at once. The next
    /// [`HttpHost::sync`] starts it again with the new one.
    pub fn regenerate(&self) -> Result<(), SecretError> {
        let config = lock(&self.config).clone();
        let mut run = lock(&self.run);
        Self::stop(&mut run);
        let Some(config) = config else {
            return Ok(());
        };
        if let Err(e) = regenerate_token(config.store.as_ref()) {
            self.held.store(true, Ordering::Relaxed);
            self.set(HttpStatus::NoToken);
            return Err(e);
        }
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.set(HttpStatus::Off);
        Ok(())
    }

    /// Binds the port and spawns the server on the host's runtime.
    fn start(
        &self,
        config: &Arc<HostConfig>,
        port: u16,
        token: SecretString,
    ) -> (Option<Serving>, HttpStatus) {
        let listener = match peeper_mcp::bind::bind_exclusive(port) {
            Ok(listener) => listener,
            Err(e) if is_busy(&e) => {
                tracing::warn!("the MCP HTTP port is in use by another program");
                return (None, HttpStatus::PortBusy);
            }
            Err(e) => {
                tracing::warn!(kind = ?e.kind(), "the MCP HTTP server could not open its port");
                return (None, HttpStatus::Failed);
            }
        };
        let mut runtime = lock(&self.runtime);
        if runtime.is_none() {
            match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(WORKERS)
                .thread_name("peeper-mcp-http")
                .enable_all()
                .build()
            {
                Ok(rt) => *runtime = Some(rt),
                Err(_) => {
                    tracing::warn!("the MCP HTTP server could not start its threads");
                    return (None, HttpStatus::Failed);
                }
            }
        }
        let Some(rt) = runtime.as_ref() else {
            return (None, HttpStatus::Failed);
        };
        let listener = {
            let _entered = rt.enter();
            match tokio::net::TcpListener::from_std(listener) {
                Ok(listener) => listener,
                Err(_) => return (None, HttpStatus::Failed),
            }
        };
        let cancel = CancellationToken::new();
        let (done, ended) = mpsc::sync_channel::<()>(0);
        let link = Arc::new(Link::new(config.connector.clone(), "http"));
        let status = self.status.clone();
        let repaint = config.repaint.clone();
        let log = config.log.clone();
        let stop = cancel.clone();
        let task = rt.spawn(async move {
            let _done = done;
            let result = peeper_mcp::http::serve(listener, link, token, stop.clone(), log).await;
            if result.is_err() && !stop.is_cancelled() {
                tracing::warn!("the MCP HTTP server stopped");
                set_status(&status, Some(&repaint), HttpStatus::Failed);
            }
        });
        tracing::info!("the MCP HTTP server is listening on loopback");
        (
            Some(Serving {
                cancel,
                ended,
                task,
            }),
            HttpStatus::Running,
        )
    }

    /// Stops the server and waits (briefly) until its listener is closed, so the port can be
    /// bound again at once and no connection with the old token outlives the stop.
    fn stop(run: &mut Option<Run>) {
        if let Some(Run {
            serving: Some(serving),
            ..
        }) = run.take()
        {
            serving.cancel.cancel();
            serving.task.abort();
            // Disconnected once the task is gone; the runtime is ours, so this cannot deadlock.
            let _ = serving.ended.recv_timeout(STOP_WAIT);
        }
    }

    fn set(&self, status: HttpStatus) {
        let repaint = lock(&self.config).as_ref().map(|c| c.repaint.clone());
        set_status(&self.status, repaint.as_ref(), status);
    }
}

impl Drop for HttpHost {
    fn drop(&mut self) {
        Self::stop(&mut lock(&self.run));
        if let Some(rt) = lock(&self.runtime).take() {
            rt.shutdown_background();
        }
    }
}

/// Another socket holds the port. Windows reports an exclusive holder as access denied.
fn is_busy(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
    )
}

fn set_status(status: &Mutex<HttpStatus>, repaint: Option<&RepaintFn>, new: HttpStatus) {
    let changed = {
        let mut now = lock(status);
        let changed = *now != new;
        *now = new;
        changed
    };
    if changed && let Some(repaint) = repaint {
        repaint();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use camdeck_core::secret::InMemorySecretStore;
    use camdeck_mcp_proto::{AppStatus, Reply};
    use rmcp::ServiceExt as _;
    use rmcp::model::{CallToolRequestParams, ContentBlock};
    use rmcp::service::{RoleClient, RunningService};
    use rmcp::transport::StreamableHttpClientTransport;
    use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpStream;

    use super::*;
    use crate::mcp::Mcp;

    #[test]
    fn a_token_has_the_prefix_256_random_bits_and_is_not_repeated() {
        let first = new_token().unwrap();
        let second = new_token().unwrap();
        let text = first.expose_secret();
        assert!(text.starts_with("pmcp_"));
        let body = URL_SAFE_NO_PAD.decode(&text["pmcp_".len()..]).unwrap();
        assert_eq!(body.len(), 32);
        assert_ne!(text, second.expose_secret());
    }

    #[test]
    fn the_token_is_made_once_kept_in_the_store_and_replaced_on_demand() {
        let store = InMemorySecretStore::new();
        let first = ensure_token(&store).unwrap();
        let again = ensure_token(&store).unwrap();
        assert_eq!(first.expose_secret(), again.expose_secret());
        let stored = store.get(&CredentialRef::new("mcp/http-token")).unwrap();
        assert_eq!(stored.expose_secret(), first.expose_secret());
        let new = regenerate_token(&store).unwrap();
        assert_ne!(new.expose_secret(), first.expose_secret());
        assert_eq!(
            ensure_token(&store).unwrap().expose_secret(),
            new.expose_secret()
        );
    }

    #[test]
    fn a_stored_value_that_is_not_our_token_is_replaced() {
        let store = InMemorySecretStore::new();
        store
            .set(
                &CredentialRef::new(TOKEN_REF),
                &SecretString::from("weak".to_owned()),
            )
            .unwrap();
        assert!(
            ensure_token(&store)
                .unwrap()
                .expose_secret()
                .starts_with("pmcp_")
        );
    }

    #[test]
    fn an_unavailable_store_is_an_error_not_a_weak_token() {
        let store = InMemorySecretStore::new();
        store.set_unavailable(true);
        assert!(ensure_token(&store).is_err());
    }

    #[test]
    fn random_ports_are_in_the_dynamic_range_and_differ_from_the_current_one() {
        for _ in 0..20 {
            let port = random_port(FIRST_PORT);
            assert!(port > FIRST_PORT, "{port}");
        }
    }

    #[test]
    fn the_stored_token_is_read_never_made() {
        let store = InMemorySecretStore::new();
        assert!(matches!(stored_token(&store), Err(SecretError::NotFound)));
        let made = ensure_token(&store).unwrap();
        assert_eq!(
            stored_token(&store).unwrap().expose_secret(),
            made.expose_secret()
        );
    }

    /// A host on the real app side ([`Mcp::connector`]), with jobs answered by a fake UI thread.
    struct Fixture {
        host: HttpHost,
        mcp: Arc<Mcp>,
        store: Arc<InMemorySecretStore>,
        lines: Arc<Mutex<Vec<String>>>,
        answering: Arc<AtomicBool>,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.answering.store(false, Ordering::SeqCst);
        }
    }

    fn fixture_with(connector: Option<Connector>) -> Fixture {
        let mcp = Arc::new(Mcp::default());
        mcp.shared.set_gates(true, false);
        let store = Arc::new(InMemorySecretStore::new());
        let lines: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink = lines.clone();
        let host = HttpHost::default();
        host.configure(HostConfig {
            store: store.clone(),
            repaint: Arc::new(|| {}),
            connector: connector.unwrap_or_else(|| mcp.connector(Arc::new(|| {}))),
            log: Arc::new(move |line| lock(&sink).push(line.to_owned())),
        });
        let answering = Arc::new(AtomicBool::new(true));
        let (jobs, on) = (mcp.clone(), answering.clone());
        std::thread::spawn(move || {
            while on.load(Ordering::SeqCst) {
                for job in jobs.take_jobs() {
                    let reply = job.call.check_gate(true, false).map(|()| {
                        Reply::Status(AppStatus {
                            app: "Peeper".into(),
                            version: "9.9.9".into(),
                            eco: false,
                            cameras_total: 0,
                            cameras_live: 0,
                            recording: 0,
                            grid: 4,
                            page: 1,
                            pages: 1,
                            agents: 1,
                            control: false,
                        })
                    });
                    let _ = job.reply.send(reply);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Fixture {
            host,
            mcp,
            store,
            lines,
            answering,
        }
    }

    fn fixture() -> Fixture {
        fixture_with(None)
    }

    fn token(f: &Fixture) -> String {
        stored_token(f.store.as_ref())
            .unwrap()
            .expose_secret()
            .to_owned()
    }

    fn port_is_free(port: u16) -> bool {
        peeper_mcp::bind::bind_exclusive(port).is_ok()
    }

    async fn client(port: u16, token: &str) -> RunningService<RoleClient, ()> {
        let config =
            StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
                .auth_header(token);
        ().serve(StreamableHttpClientTransport::from_config(config))
            .await
            .expect("client handshake")
    }

    /// One raw `initialize` on a fresh connection; the HTTP status, or 0 if none came.
    async fn initialize(port: u16, token: &str) -> u16 {
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#;
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
             Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)).await else {
            return 0;
        };
        if stream.write_all(request.as_bytes()).await.is_err() {
            return 0;
        }
        let mut text = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut text)).await;
        String::from_utf8_lossy(&text)
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }

    fn text_of(result: &rmcp::model::CallToolResult) -> String {
        result
            .content
            .iter()
            .filter_map(|c| match c {
                ContentBlock::Text(t) => Some(t.text.clone()),
                _ => None,
            })
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nothing_listens_until_it_is_wanted_and_a_stop_frees_the_port() {
        let f = fixture();
        let port = random_port(0);
        f.host.sync(None);
        assert_eq!(f.host.status(), HttpStatus::Off);
        assert!(port_is_free(port));

        f.host.sync(Some(port));
        assert_eq!(f.host.status(), HttpStatus::Running);
        assert!(!port_is_free(port), "the port is held exclusively");
        f.host.sync(Some(port));
        assert_eq!(f.host.status(), HttpStatus::Running);

        f.host.sync(None);
        assert_eq!(f.host.status(), HttpStatus::Off);
        assert!(port_is_free(port), "the port is free right after the stop");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_http_client_reaches_the_app_through_the_switches() {
        let f = fixture();
        let port = random_port(0);
        f.host.sync(Some(port));
        let client = client(port, &token(&f)).await;
        let tools = client.list_all_tools().await.unwrap();
        assert_eq!(tools.len(), 13);

        let status = client
            .call_tool(CallToolRequestParams::new("app_status"))
            .await
            .unwrap();
        assert!(status.is_error != Some(true), "{}", text_of(&status));
        assert!(text_of(&status).contains("9.9.9"));

        let eco = client
            .call_tool(
                CallToolRequestParams::new("set_eco_mode").with_arguments(
                    serde_json::json!({ "on": true })
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            )
            .await
            .unwrap();
        assert_eq!(eco.is_error, Some(true), "control is off");

        f.mcp.shared.set_gates(false, false);
        let off = client
            .call_tool(CallToolRequestParams::new("app_status"))
            .await
            .unwrap();
        assert_eq!(off.is_error, Some(true), "access is off");
        drop(client);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_busy_port_is_reported_and_not_retried_until_the_port_changes() {
        let f = fixture();
        let port = random_port(0);
        let squatter = peeper_mcp::bind::bind_exclusive(port).unwrap();
        f.host.sync(Some(port));
        assert_eq!(f.host.status(), HttpStatus::PortBusy);
        drop(squatter);
        f.host.sync(Some(port));
        assert_eq!(f.host.status(), HttpStatus::PortBusy, "not retried");
        let other = random_port(port);
        f.host.sync(Some(other));
        assert_eq!(f.host.status(), HttpStatus::Running);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn regenerating_kills_the_old_token_at_once() {
        let f = fixture();
        let port = random_port(0);
        f.host.sync(Some(port));
        let old = token(&f);
        assert_eq!(initialize(port, &old).await, 200);
        let before = f.host.generation();
        f.host.regenerate().unwrap();
        assert_eq!(f.host.generation(), before + 1);
        assert_eq!(f.host.status(), HttpStatus::Off);
        f.host.sync(Some(port));
        assert_eq!(f.host.status(), HttpStatus::Running);
        let new = token(&f);
        assert_ne!(old, new);
        assert_eq!(
            initialize(port, &old).await,
            401,
            "the old token is refused"
        );
        assert_eq!(initialize(port, &new).await, 200);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_panic_while_serving_leaves_the_server_running() {
        let panicked = Arc::new(AtomicBool::new(false));
        let flag = panicked.clone();
        let connector: Connector = Arc::new(move || {
            let flag = flag.clone();
            Box::pin(async move {
                if !flag.swap(true, Ordering::SeqCst) {
                    panic!("a bug on the app side");
                }
                Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused))
            })
        });
        let f = fixture_with(Some(connector));
        let port = random_port(0);
        f.host.sync(Some(port));
        let client = client(port, &token(&f)).await;
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            client.call_tool(CallToolRequestParams::new("app_status")),
        )
        .await;
        assert!(panicked.load(Ordering::SeqCst), "the connector ran");
        assert_eq!(f.host.status(), HttpStatus::Running);
        assert_eq!(initialize(port, &token(&f)).await, 200, "still serving");
        let after = client
            .call_tool(CallToolRequestParams::new("app_status"))
            .await
            .unwrap();
        assert_eq!(after.is_error, Some(true), "{}", text_of(&after));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_token_is_never_logged() {
        let f = fixture();
        let port = random_port(0);
        f.host.sync(Some(port));
        let good = token(&f);
        assert_eq!(
            initialize(port, "pmcp_wrong-wrong-wrong-wrong-wrong-wrong").await,
            401
        );
        assert_eq!(initialize(port, &good).await, 200);
        f.host.sync(None);
        let lines = lock(&f.lines).clone();
        assert!(!lines.is_empty(), "the refusal was logged");
        for line in lines {
            assert!(!line.contains(TOKEN_PREFIX), "{line}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dropping_the_host_frees_the_port() {
        let f = fixture();
        let port = random_port(0);
        f.host.sync(Some(port));
        assert!(!port_is_free(port));
        drop(f);
        assert!(port_is_free(port));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_regenerate_does_not_bring_the_old_token_back() {
        let f = fixture();
        let port = random_port(0);
        f.host.sync(Some(port));
        f.store.set_unavailable(true);
        assert!(f.host.regenerate().is_err());
        f.store.set_unavailable(false);
        f.host.sync(Some(port));
        assert_eq!(f.host.status(), HttpStatus::NoToken, "stays stopped");
        assert!(port_is_free(port));
        f.host.sync(None);
        f.host.sync(Some(port));
        assert_eq!(
            f.host.status(),
            HttpStatus::Running,
            "a switch cycle starts it"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_unavailable_secret_store_means_no_server_and_a_clear_status() {
        let f = fixture();
        let port = random_port(0);
        f.store.set_unavailable(true);
        f.host.sync(Some(port));
        assert_eq!(f.host.status(), HttpStatus::NoToken);
        assert!(port_is_free(port));
    }
}
