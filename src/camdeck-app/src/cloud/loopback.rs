//! The one-shot `http://127.0.0.1:<port>/auth/callback` page the browser comes back to after
//! the Google sign-in (RFC 8252, loopback redirect).
//!
//! It listens on a random port of the loopback interface only, accepts one answer that carries
//! this sign-in's `state`, and then closes. A request with the wrong `state` ends the sign-in (it
//! is not ours, or someone is guessing); requests for other paths get a 404 and are ignored.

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
/// How long one connection may take to send its request.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the wait checks for cancel.
const POLL: Duration = Duration::from_millis(50);

/// Why no code came back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallbackError {
    /// Nothing came back in time.
    Timeout,
    /// The app cancelled the wait.
    Cancelled,
    /// A callback came with another `state`.
    StateMismatch,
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
                    if let Some(done) = self.answer(stream) {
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
    fn answer(&self, mut stream: TcpStream) -> Option<Result<Zeroizing<String>, CallbackError>> {
        let target = read_target(&mut stream)?;
        let (path, query) = target.split_once('?').unwrap_or((&target, ""));
        if path != CALLBACK_PATH {
            reply(&mut stream, 404, "Not found", "Not found.");
            return None;
        }
        let Some(params) = parse_query(query) else {
            reply(&mut stream, 400, "Bad Request", BAD_PAGE);
            return Some(Err(CallbackError::StateMismatch));
        };
        if single(&params, "state") != Some(self.state.as_str()) {
            reply(&mut stream, 400, "Bad Request", BAD_PAGE);
            return Some(Err(CallbackError::StateMismatch));
        }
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

const DONE_PAGE: &str =
    "You are signed in to Peeper. You can close this tab and go back to Peeper.";
const DENIED_PAGE: &str =
    "The sign-in did not finish. You can close this tab and try again in Peeper.";
const BAD_PAGE: &str = "This sign-in link is not valid. Start the sign-in again in Peeper.";

/// The request target of a `GET`, or `None` for anything else (which gets no answer).
fn read_target(stream: &mut TcpStream) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(READ_TIMEOUT)).ok()?;
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).ok()?;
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
    fn a_wrong_or_repeated_state_is_refused_and_ends_the_sign_in() {
        for target in [
            "/auth/callback?state=evil&code=x",
            "/auth/callback?code=x",
            "/auth/callback?state=good&state=evil&code=x",
        ] {
            let (port, _, _, h) = start("good", Duration::from_secs(10));
            assert!(get(port, target).starts_with("HTTP/1.1 400"));
            assert_eq!(h.join().unwrap().unwrap_err(), CallbackError::StateMismatch);
        }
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
