//! The one-shot `http://127.0.0.1:<port>/auth/callback` page the browser comes back to after
//! the Google sign-in (RFC 8252, loopback redirect).
//!
//! It listens on a random port of the loopback interface only, accepts one answer that carries
//! this sign-in's `state`, and then closes. A request without this sign-in's `state` (not ours, or
//! someone guessing) gets a 400 and the wait goes on; requests for other paths get a 404. Every
//! connection has a total deadline, and the wait's own deadline and cancel are checked while a
//! connection is read, so a slow client cannot hold the sign-in open.

use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use super::wire::{parse_query, single};

/// Path of the callback page.
pub const CALLBACK_PATH: &str = "/auth/callback";
/// Most bytes read from one browser request.
const MAX_REQUEST: usize = 8 * 1024;
/// How long one connection may take, in total, to send its request.
const CONNECTION_LIMIT: Duration = Duration::from_secs(5);
/// How long writing one answer may block.
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
/// How often the wait checks for cancel and its deadline.
const POLL: Duration = Duration::from_millis(50);

/// Why no code came back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallbackError {
    /// Nothing came back in time.
    Timeout,
    /// The app cancelled the wait.
    Cancelled,
    /// The provider sent an `error` (the user said no, or the sign-in failed there).
    Denied,
    /// The listener failed.
    Io,
}

/// A bound, not yet answered loopback callback.
pub struct Loopback {
    listener: TcpListener,
    port: u16,
    state: String,
    connection_limit: Duration,
}

/// When one connection must give up: its own limit, the wait's deadline, or cancel.
struct Stop<'a> {
    until: Instant,
    cancel: &'a AtomicBool,
}

impl Stop<'_> {
    fn reached(&self) -> bool {
        self.cancel.load(Ordering::SeqCst) || Instant::now() >= self.until
    }
}

impl Loopback {
    /// Binds `127.0.0.1` on a port the OS picks.
    pub fn bind(state: String) -> io::Result<Loopback> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        Ok(Loopback {
            listener,
            port,
            state,
            connection_limit: CONNECTION_LIMIT,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The `redirect_to` address: the callback page with this sign-in's `state`.
    pub fn redirect_uri(&self) -> String {
        format!(
            "http://127.0.0.1:{}{CALLBACK_PATH}?state={}",
            self.port, self.state
        )
    }

    /// Waits for the browser to come back, at most `timeout`, and returns the auth code. The
    /// listener closes when this returns, whatever the outcome.
    pub fn wait(
        self,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<Zeroizing<String>, CallbackError> {
        let deadline = Instant::now() + timeout;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(CallbackError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(CallbackError::Timeout);
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    let stop = Stop {
                        until: deadline.min(Instant::now() + self.connection_limit),
                        cancel,
                    };
                    if let Some(done) = self.answer(stream, &stop) {
                        return done;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(POLL),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(CallbackError::Io),
            }
        }
    }

    /// Handles one connection. `None` means "not the callback, keep waiting".
    fn answer(
        &self,
        mut stream: TcpStream,
        stop: &Stop<'_>,
    ) -> Option<Result<Zeroizing<String>, CallbackError>> {
        let target = read_target(&mut stream, stop)?;
        let (path, query) = target.split_once('?').unwrap_or((&target, ""));
        if path != CALLBACK_PATH {
            reply(&mut stream, 404, "Not found", "Not found.");
            return None;
        }
        let ours = parse_query(query).filter(|params| {
            single(params, "state").is_some_and(|s| same_bytes(s.as_bytes(), self.state.as_bytes()))
        });
        let Some(params) = ours else {
            reply(&mut stream, 400, "Bad Request", BAD_PAGE);
            return None;
        };
        if params.iter().any(|(n, _)| n == "error") {
            reply(&mut stream, 200, "OK", DENIED_PAGE);
            return Some(Err(CallbackError::Denied));
        }
        match single(&params, "code").filter(|c| !c.is_empty() && c.len() <= 2048) {
            Some(code) => {
                let code = Zeroizing::new(code.to_owned());
                reply(&mut stream, 200, "OK", DONE_PAGE);
                Some(Ok(code))
            }
            None => {
                reply(&mut stream, 400, "Bad Request", BAD_PAGE);
                Some(Err(CallbackError::Denied))
            }
        }
    }
}

/// Compares in time that depends only on the lengths, not on where the bytes differ.
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

const DONE_PAGE: &str =
    "You are signed in to Peeper. You can close this tab and go back to Peeper.";
const DENIED_PAGE: &str =
    "The sign-in did not finish. You can close this tab and try again in Peeper.";
const BAD_PAGE: &str = "This sign-in link is not valid. Start the sign-in again in Peeper.";

/// The request target of a `GET`, or `None` for anything else, or when `stop` is reached before
/// the request is in (no answer then).
fn read_target(stream: &mut TcpStream, stop: &Stop<'_>) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT)).ok()?;
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        if stop.reached() {
            return None;
        }
        // Short reads, so the deadline and cancel are seen even when bytes trickle in.
        let left = stop.until.saturating_duration_since(Instant::now());
        stream
            .set_read_timeout(Some(left.clamp(Duration::from_millis(1), POLL)))
            .ok()?;
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => return None,
        };
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_REQUEST {
            reply(stream, 431, "Request Header Fields Too Large", "Too large.");
            return None;
        }
    }
    let text = std::str::from_utf8(&buf).ok()?;
    let line = text.lines().next()?;
    let mut parts = line.split(' ');
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    if method != "GET" || !version.starts_with("HTTP/1.") || !target.starts_with('/') {
        reply(stream, 400, "Bad Request", "Bad request.");
        return None;
    }
    Some(target.to_owned())
}

fn reply(stream: &mut TcpStream, status: u16, reason: &str, text: &str) {
    let body = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Peeper</title></head>\
         <body style=\"font-family:system-ui,sans-serif;margin:3em\"><p>{text}</p></body></html>"
    );
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn get(port: u16, target: &str) -> String {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        write!(s, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    type Waiter = std::thread::JoinHandle<Result<Zeroizing<String>, CallbackError>>;

    fn start(state: &str, timeout: Duration) -> (u16, String, Arc<AtomicBool>, Waiter) {
        let lb = Loopback::bind(state.to_owned()).unwrap();
        let (port, uri) = (lb.port(), lb.redirect_uri());
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let h = std::thread::spawn(move || lb.wait(timeout, &c));
        (port, uri, cancel, h)
    }

    #[test]
    fn the_redirect_is_on_loopback_with_the_state() {
        let lb = Loopback::bind("st".into()).unwrap();
        assert_eq!(
            lb.redirect_uri(),
            format!("http://127.0.0.1:{}/auth/callback?state=st", lb.port())
        );
        assert_ne!(lb.port(), 0);
    }

    #[test]
    fn the_code_with_the_right_state_is_returned_once_and_the_port_closes() {
        let (port, _, _, h) = start("good", Duration::from_secs(10));
        // Other paths are ignored, not fatal.
        assert!(get(port, "/favicon.ico").starts_with("HTTP/1.1 404"));
        let page = get(port, "/auth/callback?state=good&code=abc%2D1");
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert!(page.contains("no-store"));
        assert_eq!(h.join().unwrap().unwrap().as_str(), "abc-1");
        // One-shot: nobody listens any more.
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
    }

    #[test]
    fn a_wrong_or_repeated_state_gets_a_400_and_the_wait_goes_on() {
        let (port, _, _, h) = start("good", Duration::from_secs(10));
        for target in [
            "/auth/callback?state=evil&code=x",
            "/auth/callback?state=goox&code=x",
            "/auth/callback?state=goo&code=x",
            "/auth/callback?code=x",
            "/auth/callback?state=good&state=evil&code=x",
            "/auth/callback?state=good&code=%zz",
        ] {
            let page = get(port, target);
            assert!(page.starts_with("HTTP/1.1 400"), "{target}: {page}");
        }
        // The real answer still gets through afterwards.
        assert!(get(port, "/auth/callback?state=good&code=c1").starts_with("HTTP/1.1 200"));
        assert_eq!(h.join().unwrap().unwrap().as_str(), "c1");
    }

    #[test]
    fn the_state_compare_only_matches_equal_bytes() {
        assert!(same_bytes(b"abc", b"abc"));
        assert!(same_bytes(b"", b""));
        assert!(!same_bytes(b"abc", b"abx"));
        assert!(!same_bytes(b"abc", b"ab"));
        assert!(!same_bytes(b"xbc", b"abc"));
    }

    /// A client that sends one byte every 100 ms and never ends its request.
    fn drip(port: u16) -> std::thread::JoinHandle<()> {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        std::thread::spawn(move || {
            for _ in 0..100 {
                if s.write_all(b"G").is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        })
    }

    #[test]
    fn a_slow_client_cannot_hold_the_wait_past_its_deadline() {
        let (port, _, _, h) = start("s", Duration::from_millis(600));
        let started = Instant::now();
        let _d = drip(port);
        assert_eq!(h.join().unwrap().unwrap_err(), CallbackError::Timeout);
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn cancel_is_seen_while_a_slow_client_is_read() {
        let (port, _, cancel, h) = start("s", Duration::from_secs(60));
        let _d = drip(port);
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        cancel.store(true, Ordering::SeqCst);
        assert_eq!(h.join().unwrap().unwrap_err(), CallbackError::Cancelled);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_slow_client_is_dropped_after_the_connection_limit_and_the_wait_goes_on() {
        let mut lb = Loopback::bind("s".into()).unwrap();
        lb.connection_limit = Duration::from_millis(300);
        let port = lb.port();
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let h = std::thread::spawn(move || lb.wait(Duration::from_secs(30), &c));
        let _d = drip(port);
        std::thread::sleep(Duration::from_millis(100));
        let page = get(port, "/auth/callback?state=s&code=late");
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert_eq!(h.join().unwrap().unwrap().as_str(), "late");
    }

    #[test]
    fn a_provider_error_or_missing_code_is_denied() {
        let (port, _, _, h) = start("s", Duration::from_secs(10));
        get(port, "/auth/callback?state=s&error=access_denied");
        assert_eq!(h.join().unwrap().unwrap_err(), CallbackError::Denied);
        let (port, _, _, h) = start("s", Duration::from_secs(10));
        get(port, "/auth/callback?state=s");
        assert_eq!(h.join().unwrap().unwrap_err(), CallbackError::Denied);
    }

    #[test]
    fn the_wait_times_out_and_can_be_cancelled() {
        let (_, _, _, h) = start("s", Duration::from_millis(150));
        assert_eq!(h.join().unwrap().unwrap_err(), CallbackError::Timeout);
        let (_, _, cancel, h) = start("s", Duration::from_secs(30));
        cancel.store(true, Ordering::SeqCst);
        assert_eq!(h.join().unwrap().unwrap_err(), CallbackError::Cancelled);
    }

    #[test]
    fn a_post_or_an_oversized_request_gets_no_code() {
        let (port, _, cancel, h) = start("s", Duration::from_secs(10));
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        write!(s, "POST /auth/callback?state=s&code=x HTTP/1.1\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        assert!(out.starts_with("HTTP/1.1 400"));
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let _ = write!(s, "GET /{} HTTP/1.1\r\n", "a".repeat(MAX_REQUEST + 10));
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        assert!(out.starts_with("HTTP/1.1 431"), "{out}");
        cancel.store(true, Ordering::SeqCst);
        assert_eq!(h.join().unwrap().unwrap_err(), CallbackError::Cancelled);
    }
}
