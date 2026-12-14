//! Test-only access to a local Supabase stack: a plain-HTTP [`ApiHttp`] for a loopback URL (the
//! production client is HTTPS-only) and GoTrue password sign-up and sign-in for throwaway users.
//! Nothing here prints the URL, the key, an email or a token.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use zeroize::Zeroizing;

use crate::cloud::auth::Tokens;
use crate::cloud::http::{ApiHttp, ApiRequest, ApiResponse, NetError};

pub const URL_VAR: &str = "PEEPER_TEST_SYNC_URL";
pub const KEY_VAR: &str = "PEEPER_TEST_SYNC_KEY";
pub const REQUIRE_VAR: &str = "CAMDECK_REQUIRE_SYNC_LIVE";

/// HTTP/1.1 over a fresh loopback connection per request.
pub struct PlainHttp {
    host: String,
    key: Zeroizing<String>,
}

impl PlainHttp {
    /// `None` unless `url` is `http://` on a loopback host with a port.
    pub fn loopback(url: &str, key: &str) -> Option<PlainHttp> {
        let host = url.strip_prefix("http://")?.trim_end_matches('/');
        let (name, port) = host.rsplit_once(':')?;
        let local = matches!(name, "127.0.0.1" | "localhost" | "[::1]");
        (local && port.parse::<u16>().is_ok()).then(|| PlainHttp {
            host: host.to_owned(),
            key: Zeroizing::new(key.to_owned()),
        })
    }

    fn head(&self, req: &ApiRequest, len: usize) -> Option<String> {
        let mut text = format!(
            "{} {} HTTP/1.1\r\nHost: {}\r\napikey: {}\r\nAccept: application/json\r\n\
             Content-Type: application/json\r\n",
            req.method.as_str(),
            req.path_and_query,
            self.host,
            self.key.as_str()
        );
        for (name, value) in &req.headers {
            if value.bytes().any(|b| b == b'\r' || b == b'\n') {
                return None;
            }
            text.push_str(&format!("{name}: {value}\r\n"));
        }
        text.push_str(&format!(
            "Content-Length: {len}\r\nConnection: close\r\n\r\n"
        ));
        Some(text)
    }
}

impl ApiHttp for PlainHttp {
    fn send(&self, req: &ApiRequest) -> Result<ApiResponse, NetError> {
        let body = req.body.as_deref().unwrap_or("");
        let head = Zeroizing::new(
            self.head(req, body.len())
                .ok_or_else(|| NetError::Other("bad header".into()))?,
        );
        let mut stream = TcpStream::connect(&self.host).map_err(|_| NetError::Offline)?;
        let limit = Some(Duration::from_secs(30));
        stream
            .set_read_timeout(limit)
            .map_err(|_| NetError::Offline)?;
        stream
            .write_all(head.as_bytes())
            .map_err(|_| NetError::Offline)?;
        stream
            .write_all(body.as_bytes())
            .map_err(|_| NetError::Offline)?;
        let mut raw = Vec::new();
        stream
            .read_to_end(&mut raw)
            .map_err(|_| NetError::Offline)?;
        parse_response(&raw).ok_or_else(|| NetError::Other("bad answer".into()))
    }
}

fn parse_response(raw: &[u8]) -> Option<ApiResponse> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let rest = &raw[split + 4..];
    let status = head.split(' ').nth(1)?.parse().ok()?;
    let chunked = head.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    let body = if chunked {
        dechunk(rest)?
    } else {
        rest.to_vec()
    };
    Some(ApiResponse {
        status,
        body: String::from_utf8(body).ok()?,
    })
}

fn dechunk(mut rest: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = rest.windows(2).position(|w| w == b"\r\n")?;
        let size_text = std::str::from_utf8(&rest[..line_end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(rest.get(..size)?);
        rest = rest.get(size + 2..)?;
    }
}

/// A throwaway account: fresh random email and password, never printed.
pub struct User {
    pub email: String,
    password: Zeroizing<String>,
}

impl User {
    pub fn random() -> User {
        User {
            email: format!("t-{}@example.test", uuid::Uuid::new_v4()),
            password: Zeroizing::new(format!("pw-{}", uuid::Uuid::new_v4())),
        }
    }

    fn body(&self) -> Zeroizing<String> {
        Zeroizing::new(
            serde_json::json!({ "email": self.email, "password": self.password.as_str() })
                .to_string(),
        )
    }

    /// Signs the user up (email confirmation is off on the local stack) and returns the session.
    pub fn sign_up(&self, http: &Arc<PlainHttp>) -> Result<Tokens, String> {
        token_call(
            http,
            ApiRequest::post("/auth/v1/signup", (*self.body()).clone()),
        )
    }

    /// A second, independent session of the same user, as another device would hold.
    pub fn sign_in(&self, http: &Arc<PlainHttp>) -> Result<Tokens, String> {
        let path = "/auth/v1/token?grant_type=password";
        token_call(http, ApiRequest::post(path, (*self.body()).clone()))
    }
}

#[derive(Deserialize)]
struct Answer {
    access_token: String,
    refresh_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    user: AnswerUser,
}

#[derive(Deserialize)]
struct AnswerUser {
    id: String,
}

fn token_call(http: &Arc<PlainHttp>, req: ApiRequest) -> Result<Tokens, String> {
    let res = http
        .send(&req)
        .map_err(|e| format!("auth call failed: {e:?}"))?;
    if !res.ok() {
        return Err(format!("auth call answered {}", res.status));
    }
    let a: Answer = serde_json::from_str(&res.body).map_err(|_| "auth answer unreadable")?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Ok(Tokens {
        access_token: Zeroizing::new(a.access_token),
        refresh_token: Zeroizing::new(a.refresh_token),
        expires_at: now + a.expires_in.unwrap_or(3600),
        user_id: a.user.id,
        email: String::new(),
    })
}

#[test]
fn only_loopback_http_is_accepted() {
    assert!(PlainHttp::loopback("http://127.0.0.1:54321", "k").is_some());
    assert!(PlainHttp::loopback("http://localhost:54321/", "k").is_some());
    assert!(PlainHttp::loopback("https://127.0.0.1:54321", "k").is_none());
    assert!(PlainHttp::loopback("http://example.com:54321", "k").is_none());
    assert!(PlainHttp::loopback("http://127.0.0.1", "k").is_none());
}

#[test]
fn chunked_answers_are_joined() {
    let raw =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n[1,\r\n2\r\n2]\r\n0\r\n\r\n";
    let res = parse_response(raw).expect("parsed");
    assert_eq!((res.status, res.body.as_str()), (200, "[1,2]"));
}
