//! The Streamable HTTP front door of Peeper's in-process MCP server (ADR-0047).
//!
//! [`PeeperMcp`] answers here over a [`Link`] to Peeper's app side, so the Allow and Control
//! switches apply to every HTTP caller. This
//! module only adds the defences a TCP port needs, in this order, before rmcp sees a byte:
//!
//! 1. `Host` must be `127.0.0.1:<port>`, `localhost:<port>` or `[::1]:<port>` (DNS rebinding): 403.
//! 2. A request that carries an `Origin` is refused, as browsers always send one: 403.
//! 3. `Authorization: Bearer <token>` must match, compared in constant time: 401.
//! 4. Path `/mcp` only: 404. POST only: 405. `Content-Type: application/json`: 415.
//!
//! rmcp then checks `Accept` (406) and the body size (413) and serves statelessly (no sessions)
//! with plain JSON answers. At most [`MAX_IN_FLIGHT`] requests run at once. The token is never
//! logged, and nothing that a caller sent is logged either, only fixed words and counts.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::header::{ALLOW, AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, HOST, ORIGIN};
use http::{HeaderMap, Method, Request, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt as _, Full};
use hyper_util::rt::{TokioIo, TokioTimer};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};
use secrecy::{ExposeSecret as _, SecretString};
use subtle::ConstantTimeEq as _;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tower_service::Service as _;

use crate::{Link, PeeperMcp};

/// The one path the server answers on.
pub const MCP_PATH: &str = "/mcp";
/// Largest request body, in bytes.
pub const MAX_BODY: usize = 1 << 20;
/// Requests served at the same time; more get 503.
pub const MAX_IN_FLIGHT: usize = 8;
/// Open connections; more are closed at once.
pub const MAX_CONNECTIONS: usize = 32;
/// A request that takes longer than this in total is dropped (a tool call is capped lower).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(75);

const _: () = assert!(REQUEST_TIMEOUT.as_secs() > crate::CALL_TIMEOUT.as_secs());
/// A client has this long to send each request's headers. hyper also applies it while an idle
/// keep-alive connection waits for its next request, so such a connection closes after this long
/// and the client opens a new one. Short on purpose: the agent is on this PC and sends headers at
/// once, while a connection that has not authenticated yet holds one of the few connection slots.
pub const HEADER_TIMEOUT: Duration = Duration::from_secs(3);
/// Failed sign-ins in [`FAILURE_WINDOW`] after which each further failing request (and only that
/// one, never a request with the right token) waits [`FAILURE_DELAY`].
pub const FAILURES_BEFORE_DELAY: usize = 10;
pub const FAILURE_WINDOW: Duration = Duration::from_secs(60);
pub const FAILURE_DELAY: Duration = Duration::from_secs(1);
/// Failures that may wait [`FAILURE_DELAY`] at once. A failure past this answers at once, so a
/// flood of bad tokens cannot hold the connection slots a real client needs.
pub const MAX_DELAYED: usize = 4;
/// Shortest token accepted at start: an empty or tiny token would let anyone in.
pub const MIN_TOKEN_LEN: usize = 32;
/// Longest header block hyper reads.
const MAX_HEADER_BYTES: usize = 16 * 1024;

type Body = BoxBody<Bytes, Infallible>;

/// Where fixed, value-free log lines go.
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// Why a request was turned away. The words are the only thing ever logged about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    Host,
    Origin,
    Token,
    Path,
    Method,
    ContentType,
    Size,
    Busy,
}

impl Refusal {
    fn status(self) -> StatusCode {
        match self {
            Refusal::Host | Refusal::Origin => StatusCode::FORBIDDEN,
            Refusal::Token => StatusCode::UNAUTHORIZED,
            Refusal::Path => StatusCode::NOT_FOUND,
            Refusal::Method => StatusCode::METHOD_NOT_ALLOWED,
            Refusal::ContentType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Refusal::Size => StatusCode::PAYLOAD_TOO_LARGE,
            Refusal::Busy => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Refusal::Host => "host not allowed",
            Refusal::Origin => "origin not allowed",
            Refusal::Token => "missing or wrong token",
            Refusal::Path => "unknown path",
            Refusal::Method => "method not allowed",
            Refusal::ContentType => "content type not allowed",
            Refusal::Size => "body too large",
            Refusal::Busy => "too many requests at once",
        }
    }

    fn response(self) -> Response<Body> {
        let mut builder = Response::builder().status(self.status());
        builder = match self {
            Refusal::Token => builder.header(http::header::WWW_AUTHENTICATE, "Bearer"),
            Refusal::Method => builder.header(ALLOW, "POST"),
            Refusal::Busy => builder.header(http::header::RETRY_AFTER, "1"),
            _ => builder,
        };
        builder
            .header(CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Full::new(Bytes::from_static(b"")).boxed())
            .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()).boxed()))
    }
}

/// Failed sign-ins in the last minute, to slow down guessing.
#[derive(Default)]
struct Failures {
    recent: VecDeque<Instant>,
}

impl Failures {
    /// Notes one failure at `now`; returns how many there were in the window, this one included.
    fn record(&mut self, now: Instant) -> usize {
        while self
            .recent
            .front()
            .is_some_and(|t| now.duration_since(*t) > FAILURE_WINDOW)
        {
            self.recent.pop_front();
        }
        self.recent.push_back(now);
        self.recent.len()
    }
}

/// `true` when the request's single `Host` header names this server on a loopback name and port.
fn host_allowed(headers: &HeaderMap, port: u16) -> bool {
    let mut hosts = headers.get_all(HOST).iter();
    let (Some(host), None) = (hosts.next(), hosts.next()) else {
        return false;
    };
    let Ok(host) = host.to_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
    ]
    .contains(&host)
}

/// The bearer token of a request with exactly one `Authorization` header.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return None;
    };
    let value = value.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(token.trim_matches(' '))
}

fn is_json(headers: &HeaderMap) -> bool {
    let mut values = headers.get_all(CONTENT_TYPE).iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return false;
    };
    value.to_str().is_ok_and(|v| {
        v.split(';')
            .next()
            .is_some_and(|essence| essence.trim().eq_ignore_ascii_case("application/json"))
    })
}

/// Everything one request needs, cheap to clone per connection.
#[derive(Clone)]
struct Front {
    port: u16,
    token: Arc<SecretString>,
    mcp: StreamableHttpService<PeeperMcp, NeverSessionManager>,
    in_flight: Arc<Semaphore>,
    failures: Arc<Mutex<Failures>>,
    delayed: Arc<Semaphore>,
    log: Log,
}

impl Front {
    fn new(link: Arc<Link>, port: u16, token: SecretString, log: Log) -> Front {
        let hosts = [
            format!("127.0.0.1:{port}"),
            format!("localhost:{port}"),
            format!("[::1]:{port}"),
        ];
        let config = StreamableHttpServerConfig::default()
            .with_allowed_hosts(hosts)
            .with_allowed_origins(Vec::<String>::new())
            .enforce_origin_validation()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_sse_keep_alive(None)
            .with_max_request_body_bytes(MAX_BODY);
        let mcp = StreamableHttpService::new(
            move || Ok(PeeperMcp::new(link.clone())),
            Arc::new(NeverSessionManager::default()),
            config,
        );
        Front {
            port,
            token: Arc::new(token),
            mcp,
            in_flight: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            failures: Arc::default(),
            delayed: Arc::new(Semaphore::new(MAX_DELAYED)),
            log,
        }
    }

    /// The first defence that refuses this request, if any.
    fn check<B>(&self, request: &Request<B>) -> Result<(), Refusal> {
        let headers = request.headers();
        if !host_allowed(headers, self.port) {
            return Err(Refusal::Host);
        }
        if headers.contains_key(ORIGIN) {
            return Err(Refusal::Origin);
        }
        let given = bearer(headers).unwrap_or("");
        let right = self.token.expose_secret();
        if given.is_empty() || !bool::from(given.as_bytes().ct_eq(right.as_bytes())) {
            return Err(Refusal::Token);
        }
        if request.uri().path() != MCP_PATH {
            return Err(Refusal::Path);
        }
        if request.method() != Method::POST {
            return Err(Refusal::Method);
        }
        if !is_json(headers) {
            return Err(Refusal::ContentType);
        }
        let too_big = headers
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<usize>().ok())
            .is_some_and(|len| len > MAX_BODY);
        if too_big {
            return Err(Refusal::Size);
        }
        Ok(())
    }

    async fn refuse(&self, why: Refusal) -> Response<Body> {
        if why == Refusal::Token {
            let count = {
                let mut failures = self
                    .failures
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                failures.record(Instant::now())
            };
            (self.log)(&format!(
                "http: refused ({}); {count} in the last minute",
                why.word()
            ));
            if count >= FAILURES_BEFORE_DELAY
                && let Ok(_waiting) = self.delayed.clone().try_acquire_owned()
            {
                tokio::time::sleep(FAILURE_DELAY).await;
            }
        } else {
            (self.log)(&format!("http: refused ({})", why.word()));
        }
        why.response()
    }

    async fn handle(&self, request: Request<hyper::body::Incoming>) -> Response<Body> {
        if let Err(why) = self.check(&request) {
            return self.refuse(why).await;
        }
        let Ok(_permit) = self.in_flight.clone().try_acquire_owned() else {
            return self.refuse(Refusal::Busy).await;
        };
        let mut mcp = self.mcp.clone();
        match tokio::time::timeout(REQUEST_TIMEOUT, mcp.call(request)).await {
            Ok(Ok(response)) => response,
            Ok(Err(never)) => match never {},
            Err(_) => Response::builder()
                .status(StatusCode::REQUEST_TIMEOUT)
                .body(Full::new(Bytes::new()).boxed())
                .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()).boxed())),
        }
    }
}

/// Serves MCP over HTTP on `listener` until `cancel` fires. `listener` must be bound to a loopback
/// address, and ideally exclusively (see the binary's `bind` module); anything else is refused.
pub async fn serve(
    listener: TcpListener,
    link: Arc<Link>,
    token: SecretString,
    cancel: CancellationToken,
    log: Log,
) -> io::Result<()> {
    let addr = listener.local_addr()?;
    if !addr.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the HTTP server only listens on a loopback address",
        ));
    }
    if token.expose_secret().len() < MIN_TOKEN_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the token is too short",
        ));
    }
    let front = Front::new(link, addr.port(), token, log.clone());
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut connections = JoinSet::new();
    loop {
        let accepted = tokio::select! {
            () = cancel.cancelled() => return Ok(()),
            accepted = listener.accept() => accepted,
        };
        while connections.try_join_next().is_some() {}
        let Ok((stream, _)) = accepted else {
            // A reset while accepting is not fatal; do not spin if the error repeats.
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            log("http: too many connections; one was closed");
            continue;
        };
        let front = front.clone();
        connections.spawn(async move {
            let service = hyper::service::service_fn(move |request| {
                let front = front.clone();
                async move { Ok::<_, Infallible>(front.handle(request).await) }
            });
            let mut http = hyper::server::conn::http1::Builder::new();
            http.timer(TokioTimer::new())
                .header_read_timeout(HEADER_TIMEOUT)
                .max_buf_size(MAX_HEADER_BYTES);
            let _ = http.serve_connection(TokioIo::new(stream), service).await;
            drop(slot);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(
                http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                http::HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    #[test]
    fn only_loopback_names_with_our_port_are_hosts() {
        for ok in [
            "127.0.0.1:50000",
            "localhost:50000",
            "[::1]:50000",
            "LOCALHOST:50000",
        ] {
            assert!(host_allowed(&headers(&[("host", ok)]), 50000), "{ok}");
        }
        for bad in [
            "evil.example",
            "evil.example:50000",
            "127.0.0.1",
            "127.0.0.1:50001",
            "127.0.0.1.evil.example:50000",
            "0.0.0.0:50000",
            "",
        ] {
            assert!(!host_allowed(&headers(&[("host", bad)]), 50000), "{bad}");
        }
        assert!(!host_allowed(&HeaderMap::new(), 50000), "no Host at all");
        assert!(
            !host_allowed(
                &headers(&[("host", "127.0.0.1:50000"), ("host", "evil.example")]),
                50000
            ),
            "two Host headers"
        );
    }

    #[test]
    fn a_bearer_token_is_read_only_from_one_well_formed_header() {
        assert_eq!(
            bearer(&headers(&[("authorization", "Bearer abc")])),
            Some("abc")
        );
        assert_eq!(
            bearer(&headers(&[("authorization", "bearer abc")])),
            Some("abc")
        );
        assert_eq!(bearer(&headers(&[("authorization", "Basic abc")])), None);
        assert_eq!(bearer(&headers(&[("authorization", "abc")])), None);
        assert_eq!(bearer(&HeaderMap::new()), None);
        assert_eq!(
            bearer(&headers(&[
                ("authorization", "Bearer abc"),
                ("authorization", "Bearer abc")
            ])),
            None,
            "a repeated header is refused"
        );
    }

    #[test]
    fn json_content_type_ignores_parameters_and_case() {
        assert!(is_json(&headers(&[("content-type", "application/json")])));
        assert!(is_json(&headers(&[(
            "content-type",
            "Application/JSON; charset=utf-8"
        )])));
        assert!(!is_json(&headers(&[("content-type", "text/plain")])));
        assert!(!is_json(&headers(&[("content-type", "application/jsonp")])));
        assert!(!is_json(&HeaderMap::new()));
    }

    #[test]
    fn failures_older_than_a_minute_stop_counting() {
        let mut failures = Failures::default();
        let start = Instant::now();
        assert_eq!(failures.record(start), 1);
        assert_eq!(failures.record(start + Duration::from_secs(30)), 2);
        assert_eq!(failures.record(start + Duration::from_secs(61)), 2);
        assert_eq!(failures.record(start + Duration::from_secs(200)), 1);
    }
}
